mod media_keys;

use std::fs::{File, OpenOptions, TryLockError};
use std::future::Future;
use std::io;
#[cfg(any(all(windows, not(debug_assertions)), test))]
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use media_keys::{MediaKeyBridge, bind_window_media_keys};
use serde::Serialize;
use souvlaki::MediaControlEvent;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};
#[cfg(not(debug_assertions))]
use tauri_plugin_updater::UpdaterExt;
use tunify_audio::LocalProxyServer;
use tunify_audio::desktop::{DesktopPlayer, EngineEvent};
use tunify_backend::engine::{
    AUDIO_LEVEL_EVENT, PLAYBACK_EVENT, SABR_REQUIRED_EVENT, SPOTIFY_PROGRESS_EVENT,
};
use tunify_backend::{
    AiPlaylistResponse, AudioBackend, AudioLevelPayload, BackendSink, SabrRequiredPayload,
    TunifyEngine, UpdateInfo,
};
#[cfg(any(not(debug_assertions), test))]
use tunify_core::UpdateChannel;
use tunify_core::{
    AppSettings, EqSettings, LyricsResult, PlaybackDispatch, PlaybackState, Playlist,
    PlaylistDetail, SearchSuggestions, SpotifyImportResult, Track, TransparencySnapshot,
};

const BG_WORKER_URL: &str = "https://www.youtube.com/robots.txt";
const BG_READY_INITIAL_TIMEOUT: Duration = Duration::from_secs(7);
const BG_READY_RETRY_TIMEOUT: Duration = Duration::from_secs(8);
const BG_MINT_TIMEOUT: Duration = Duration::from_secs(12);
#[cfg(all(windows, not(debug_assertions)))]
const MAX_LOG_BYTES: u64 = 1024 * 1024;

type SharedEngine = Arc<TunifyEngine>;
type PendingDesktopUpdate = Mutex<Option<(Option<String>, tauri_plugin_updater::Update)>>;

struct SingleInstanceGuard(#[allow(dead_code)] File);

struct ShutdownState {
    meter_stop: Arc<AtomicBool>,
    sink: Arc<TauriSink>,
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn acquire_single_instance_lock(data_dir: &Path) -> io::Result<Option<SingleInstanceGuard>> {
    std::fs::create_dir_all(data_dir)?;
    let lock_path = data_dir.join("tunify.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(SingleInstanceGuard(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

#[cfg(any(all(windows, not(debug_assertions)), test))]
struct RotatingFileState {
    file: File,
    len: u64,
    max_bytes: u64,
}

#[cfg(any(all(windows, not(debug_assertions)), test))]
#[derive(Clone)]
struct RotatingFileWriter {
    state: Arc<Mutex<RotatingFileState>>,
}

#[cfg(any(all(windows, not(debug_assertions)), test))]
impl RotatingFileWriter {
    fn open(path: &Path, max_bytes: u64) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new().create(true).write(true).open(path)?;
        let len = file.seek(SeekFrom::End(0))?;
        Ok(Self {
            state: Arc::new(Mutex::new(RotatingFileState {
                file,
                len,
                max_bytes,
            })),
        })
    }
}

#[cfg(any(all(windows, not(debug_assertions)), test))]
struct RotatingFileGuard<'a>(MutexGuard<'a, RotatingFileState>);

#[cfg(any(all(windows, not(debug_assertions)), test))]
impl Write for RotatingFileGuard<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0.len.saturating_add(buf.len() as u64) > self.0.max_bytes {
            self.0.file.set_len(0)?;
            self.0.file.seek(SeekFrom::Start(0))?;
            self.0.len = 0;
        }
        let written = self.0.file.write(buf)?;
        self.0.len = self.0.len.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.file.flush()
    }
}

#[cfg(any(all(windows, not(debug_assertions)), test))]
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for RotatingFileWriter {
    type Writer = RotatingFileGuard<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        RotatingFileGuard(lock_unpoisoned(&self.state))
    }
}

fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        "tunify_app_lib=info,tunify_backend=info,tunify_audio=info,tunify_yt=info".into()
    });

    #[cfg(all(windows, not(debug_assertions)))]
    {
        let log_path = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("dev.tunify.app")
            .join("tunify.log");
        if let Ok(writer) = RotatingFileWriter::open(&log_path, MAX_LOG_BYTES) {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(writer)
                .try_init();
            return;
        }
    }

    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DesktopUpdateMetadata {
    current_version: String,
    version: String,
    body: Option<String>,
    date: Option<String>,
}

#[allow(dead_code)]
#[derive(Clone, Serialize)]
#[serde(tag = "event", content = "data")]
enum DesktopDownloadEvent {
    #[serde(rename_all = "camelCase")]
    Started {
        content_length: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    Progress {
        chunk_length: usize,
    },
    Finished,
}

#[cfg(any(not(debug_assertions), test))]
fn is_allowed_manifest_url(raw: &str) -> Result<tauri::Url, String> {
    let parsed = tauri::Url::parse(raw.trim()).map_err(|e| format!("Invalid update URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("Update manifest must use HTTPS".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Update manifest URL must not include credentials".to_string());
    }
    if parsed.port().is_some() {
        return Err("Update manifest URL must not specify a custom port".to_string());
    }
    let host = parsed
        .host_str()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match host.as_str() {
        "github.com" => {
            if parsed
                .path()
                .to_ascii_lowercase()
                .starts_with("/gokulanand14/tunify/")
            {
                Ok(parsed)
            } else {
                Err("Untrusted GitHub repository for update manifest".to_string())
            }
        }
        "release-assets.githubusercontent.com" | "objects.githubusercontent.com" => Ok(parsed),
        _ => Err("Untrusted update manifest host".to_string()),
    }
}

#[cfg(any(not(debug_assertions), test))]
fn format_offset_datetime_rfc3339(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    offset_seconds: i32,
) -> String {
    if offset_seconds == 0 {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
    } else {
        let sign = if offset_seconds < 0 { '-' } else { '+' };
        let abs = offset_seconds.unsigned_abs();
        let off_h = abs / 3600;
        let off_m = (abs % 3600) / 60;
        format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{sign}{off_h:02}:{off_m:02}"
        )
    }
}

#[cfg(any(not(debug_assertions), test))]
fn is_applicable_desktop_update(current: &str, candidate: &str, channel: UpdateChannel) -> bool {
    if !tunify_backend::updater::is_newer_version(current, candidate) {
        return false;
    }
    let base = candidate.trim().split('+').next().unwrap_or("");
    if channel == UpdateChannel::Stable && base.contains('-') {
        return false;
    }
    true
}

#[cfg(not(debug_assertions))]
async fn resolve_desktop_update(
    app: &AppHandle,
    manifest_url: Option<&str>,
    timeout: Duration,
) -> Result<Option<tauri_plugin_updater::Update>, String> {
    let mut builder = app.updater_builder().timeout(timeout);
    if let Some(raw) = manifest_url.map(str::trim).filter(|s| !s.is_empty()) {
        let url = is_allowed_manifest_url(raw)?;
        builder = builder.endpoints(vec![url]).map_err(|e| e.to_string())?;
    }
    let updater = builder.build().map_err(|e| e.to_string())?;
    updater.check().await.map_err(|e| e.to_string())
}

struct TauriSink {
    app: AppHandle,
    media_keys: Mutex<Option<MediaKeyBridge>>,
}

impl TauriSink {
    fn new(app: AppHandle) -> Self {
        Self {
            app,
            media_keys: Mutex::new(None),
        }
    }

    fn set_media_keys(&self, bridge: Option<MediaKeyBridge>) {
        *lock_unpoisoned(&self.media_keys) = bridge;
    }

    fn shutdown_media_keys(&self) {
        if let Some(bridge) = lock_unpoisoned(&self.media_keys).take() {
            bridge.shutdown();
        }
    }
}

impl BackendSink for TauriSink {
    fn emit_playback(&self, state: &PlaybackState) {
        let _ = self.app.emit(PLAYBACK_EVENT, state);
        if let Some(bridge) = lock_unpoisoned(&self.media_keys).as_ref() {
            bridge.sync(state);
        }
    }

    fn emit_sabr_required(&self, payload: &SabrRequiredPayload) {
        let _ = self.app.emit(SABR_REQUIRED_EVENT, payload);
    }

    fn emit_audio_level(&self, payload: &AudioLevelPayload) {
        let _ = self.app.emit(AUDIO_LEVEL_EVENT, payload);
    }

    fn emit_spotify_progress(&self, payload: &tunify_core::SpotifyImportProgress) {
        let _ = self.app.emit(SPOTIFY_PROGRESS_EVENT, payload);
    }
}

struct DesktopAudioBackend {
    app: AppHandle,
    player: DesktopPlayer,
    proxy: Mutex<Option<LocalProxyServer>>,
    bg_req_seq: AtomicU64,
    bg_needs_reload: AtomicBool,
}

impl DesktopAudioBackend {
    fn new(app: AppHandle, player: DesktopPlayer) -> Self {
        Self {
            app,
            player,
            proxy: Mutex::new(None),
            bg_req_seq: AtomicU64::new(0),
            bg_needs_reload: AtomicBool::new(false),
        }
    }

    fn set_proxy(&self, proxy: LocalProxyServer) {
        *lock_unpoisoned(&self.proxy) = Some(proxy);
    }
}

impl AudioBackend for DesktopAudioBackend {
    fn load_cached(
        &self,
        path: PathBuf,
        _proxy_url: String,
        volume: f32,
        loudness_db: Option<f32>,
    ) -> Result<Option<f64>, String> {
        self.player
            .load_and_play(path, volume, loudness_db)
            .map_err(|e| e.to_string())
    }

    fn load_ephemeral(
        &self,
        bytes: Vec<u8>,
        _proxy_url: String,
        volume: f32,
        loudness_db: Option<f32>,
    ) -> Result<Option<f64>, String> {
        self.player
            .load_and_play_bytes(bytes, volume, loudness_db)
            .map_err(|e| e.to_string())
    }

    fn load_stream(&self, _proxy_url: String, _volume: f32) -> Result<Option<f64>, String> {
        Err("Desktop audio backend requires cached or ingested bytes".to_string())
    }

    fn play(&self) {
        self.player.play();
    }

    fn pause(&self) {
        self.player.pause();
    }

    fn stop(&self) {
        self.player.stop();
    }

    fn seek(&self, position_secs: f64) {
        self.player.seek(position_secs);
    }

    fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    fn set_eq(&self, eq: &EqSettings) {
        self.player.set_eq(eq.clone());
    }

    fn position_secs(&self) -> f64 {
        self.player.position_secs()
    }

    fn mint_po_token<'a>(
        &'a self,
        video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let proxy = lock_unpoisoned(&self.proxy)
                .clone()
                .ok_or_else(|| "Proxy server unavailable".to_string())?;

            if proxy.wait_bg_ready(BG_READY_INITIAL_TIMEOUT).await.is_ok() {
                self.bg_needs_reload.store(false, Ordering::Relaxed);
            } else {
                proxy.reset_bg_ready();
                if let Some(win) = self.app.get_webview_window("tunify-bg") {
                    let force_navigate = self.bg_needs_reload.swap(false, Ordering::Relaxed);
                    let eval_failed = if force_navigate {
                        true
                    } else {
                        win.eval(
                            "if (typeof window.__tunifyReinit === 'function') { window.__tunifyReinit(); } else { window.location.replace('https://www.youtube.com/robots.txt'); }",
                        )
                        .is_err()
                    };
                    if eval_failed {
                        if let Ok(bg_url) = BG_WORKER_URL.parse::<tauri::Url>() {
                            if let Err(err) = win.navigate(bg_url) {
                                tracing::warn!(error = %err, "failed to re-navigate tunify-bg");
                            }
                        }
                    }
                    self.bg_needs_reload.store(true, Ordering::Relaxed);
                }
                proxy.wait_bg_ready(BG_READY_RETRY_TIMEOUT).await?;
                self.bg_needs_reload.store(false, Ordering::Relaxed);
            }

            let Some(bg_win) = self.app.get_webview_window("tunify-bg") else {
                return Err("BotGuard helper window is unavailable".to_string());
            };

            let seq = self.bg_req_seq.fetch_add(1, Ordering::Relaxed);
            let req_id = format!("po-{seq}");
            let rx = proxy.register_bg_mint(req_id.clone());

            let req_json = serde_json::to_string(&req_id).map_err(|e| e.to_string())?;
            let vid_json = serde_json::to_string(video_id).map_err(|e| e.to_string())?;
            let js = format!("window.__tunifyMint && window.__tunifyMint({req_json}, {vid_json});");
            if let Err(err) = bg_win.eval(&js) {
                proxy.drop_bg_mint(&req_id);
                return Err(format!("Failed to invoke BotGuard helper: {err}"));
            }

            match tokio::time::timeout(BG_MINT_TIMEOUT, rx).await {
                Ok(Ok(res)) => res,
                Ok(Err(_)) => {
                    proxy.drop_bg_mint(&req_id);
                    Err("BotGuard helper dropped response".to_string())
                }
                Err(_) => {
                    proxy.drop_bg_mint(&req_id);
                    Err("Timed out minting WebPO token".to_string())
                }
            }
        })
    }
}

#[tauri::command]
async fn search_music(state: State<'_, SharedEngine>, query: String) -> Result<Vec<Track>, String> {
    state.search_music(query).await
}

#[tauri::command]
async fn get_search_suggestions(
    state: State<'_, SharedEngine>,
    query: String,
) -> Result<SearchSuggestions, String> {
    state.get_search_suggestions(query).await
}

#[tauri::command]
async fn get_proxy_base_url(state: State<'_, SharedEngine>) -> Result<String, String> {
    Ok(state.get_proxy_base_url())
}

#[tauri::command]
async fn mint_po_token(state: State<'_, SharedEngine>, video_id: String) -> Result<String, String> {
    state.mint_po_token(video_id).await
}

#[tauri::command]
async fn extract_watch_sabr(
    state: State<'_, SharedEngine>,
    video_id: String,
) -> Result<String, String> {
    state.extract_watch_sabr(video_id).await
}

#[tauri::command]
async fn sabr_fetch(
    state: State<'_, SharedEngine>,
    payload_json: String,
) -> Result<String, String> {
    state.sabr_fetch(payload_json).await
}

#[tauri::command]
async fn get_home_recommendations(state: State<'_, SharedEngine>) -> Result<Vec<Track>, String> {
    state.get_home_recommendations().await
}

#[tauri::command]
async fn get_track_radio(
    state: State<'_, SharedEngine>,
    video_id: String,
) -> Result<Vec<Track>, String> {
    state.get_track_radio(video_id).await
}

#[tauri::command]
async fn import_youtube_playlist(
    state: State<'_, SharedEngine>,
    url_or_id: String,
    playlist_name: Option<String>,
) -> Result<PlaylistDetail, String> {
    state
        .import_youtube_playlist(url_or_id, playlist_name)
        .await
}

#[tauri::command]
async fn import_spotify_playlist(
    state: State<'_, SharedEngine>,
    url_or_id: String,
    playlist_name: Option<String>,
) -> Result<SpotifyImportResult, String> {
    state
        .import_spotify_playlist(url_or_id, playlist_name)
        .await
}

#[tauri::command]
async fn import_spotify_csv(
    state: State<'_, SharedEngine>,
    csv_content: String,
    playlist_name: Option<String>,
) -> Result<SpotifyImportResult, String> {
    state.import_spotify_csv(csv_content, playlist_name).await
}

#[tauri::command]
async fn sync_spotify_playlist(
    state: State<'_, SharedEngine>,
    playlist_id: String,
) -> Result<SpotifyImportResult, String> {
    state.sync_spotify_playlist(playlist_id).await
}

#[tauri::command]
async fn play_track(
    state: State<'_, SharedEngine>,
    track: Track,
    queue: Option<Vec<Track>>,
    start_index: Option<usize>,
) -> Result<PlaybackDispatch, String> {
    state.inner().play_track(track, queue, start_index).await
}

#[tauri::command]
async fn replace_queue_preserving_current(
    state: State<'_, SharedEngine>,
    track: Track,
    upcoming: Vec<Track>,
) -> Result<PlaybackState, String> {
    state
        .replace_queue_preserving_current(track, upcoming)
        .await
}

#[tauri::command]
async fn commit_ingested_track(
    state: State<'_, SharedEngine>,
    track: Track,
    codec: String,
    bitrate_kbps: u32,
    source_host: String,
    loudness_db: Option<f32>,
) -> Result<PlaybackState, String> {
    state
        .inner()
        .commit_ingested_track(track, codec, bitrate_kbps, source_host, loudness_db)
        .await
}

#[tauri::command]
async fn report_playback_error(
    state: State<'_, SharedEngine>,
    track_id: String,
    message: String,
) -> Result<PlaybackState, String> {
    state.report_playback_error(track_id, message).await
}

#[tauri::command]
async fn toggle_play_pause(state: State<'_, SharedEngine>) -> Result<PlaybackState, String> {
    state.toggle_play_pause().await
}

#[tauri::command]
async fn next_track(state: State<'_, SharedEngine>) -> Result<PlaybackDispatch, String> {
    state.inner().next_track().await
}

#[tauri::command]
async fn previous_track(state: State<'_, SharedEngine>) -> Result<PlaybackDispatch, String> {
    state.inner().previous_track().await
}

#[tauri::command]
async fn seek_to(
    state: State<'_, SharedEngine>,
    position_secs: f64,
) -> Result<PlaybackState, String> {
    state.seek_to(position_secs).await
}

#[tauri::command]
async fn set_volume(state: State<'_, SharedEngine>, volume: f32) -> Result<PlaybackState, String> {
    state.set_volume(volume).await
}

#[tauri::command]
async fn toggle_shuffle(state: State<'_, SharedEngine>) -> Result<PlaybackState, String> {
    state.toggle_shuffle().await
}

#[tauri::command]
async fn cycle_repeat(state: State<'_, SharedEngine>) -> Result<PlaybackState, String> {
    state.cycle_repeat().await
}

#[tauri::command]
async fn enqueue_track(
    state: State<'_, SharedEngine>,
    track: Track,
    play_next: bool,
) -> Result<PlaybackState, String> {
    state.enqueue_track(track, play_next).await
}

#[tauri::command]
async fn remove_from_queue(
    state: State<'_, SharedEngine>,
    index: usize,
) -> Result<PlaybackState, String> {
    state.remove_from_queue(index).await
}

#[tauri::command]
async fn move_queue_item(
    state: State<'_, SharedEngine>,
    from_index: usize,
    to_index: usize,
) -> Result<PlaybackState, String> {
    state.move_queue_item(from_index, to_index).await
}

#[tauri::command]
async fn clear_queue(state: State<'_, SharedEngine>) -> Result<PlaybackState, String> {
    state.clear_queue().await
}

#[tauri::command]
async fn get_playback_state(state: State<'_, SharedEngine>) -> Result<PlaybackState, String> {
    Ok(state.get_playback_state())
}

#[tauri::command]
async fn toggle_like(state: State<'_, SharedEngine>, track: Track) -> Result<bool, String> {
    state.toggle_like(track).await
}

#[tauri::command]
async fn list_liked_tracks(state: State<'_, SharedEngine>) -> Result<Vec<Track>, String> {
    state.list_liked_tracks().await
}

#[tauri::command]
async fn list_history(
    state: State<'_, SharedEngine>,
    limit: Option<usize>,
) -> Result<Vec<Track>, String> {
    state.list_history(limit).await
}

#[tauri::command]
async fn list_playlists(state: State<'_, SharedEngine>) -> Result<Vec<Playlist>, String> {
    state.list_playlists().await
}

#[tauri::command]
async fn create_playlist(
    state: State<'_, SharedEngine>,
    name: String,
    description: Option<String>,
) -> Result<Playlist, String> {
    state.create_playlist(name, description).await
}

#[tauri::command]
async fn delete_playlist(
    state: State<'_, SharedEngine>,
    playlist_id: String,
) -> Result<(), String> {
    state.delete_playlist(playlist_id).await
}

#[tauri::command]
async fn get_playlist_detail(
    state: State<'_, SharedEngine>,
    playlist_id: String,
) -> Result<PlaylistDetail, String> {
    state.get_playlist_detail(playlist_id).await
}

#[tauri::command]
async fn add_track_to_playlist(
    state: State<'_, SharedEngine>,
    playlist_id: String,
    track: Track,
) -> Result<(), String> {
    state.add_track_to_playlist(playlist_id, track).await
}

#[tauri::command]
async fn remove_track_from_playlist(
    state: State<'_, SharedEngine>,
    playlist_id: String,
    position: usize,
) -> Result<(), String> {
    state
        .remove_track_from_playlist(playlist_id, position)
        .await
}

#[tauri::command]
async fn replace_playlist_track(
    state: State<'_, SharedEngine>,
    playlist_id: String,
    position: usize,
    track: Track,
) -> Result<PlaylistDetail, String> {
    state
        .replace_playlist_track(playlist_id, position, track)
        .await
}

#[tauri::command]
async fn export_library_json(state: State<'_, SharedEngine>) -> Result<String, String> {
    state.export_library_json().await
}

#[tauri::command]
async fn import_library_json(
    state: State<'_, SharedEngine>,
    json: String,
) -> Result<usize, String> {
    state.import_library_json(json).await
}

#[tauri::command]
async fn set_incognito_mode(
    state: State<'_, SharedEngine>,
    enabled: bool,
) -> Result<PlaybackState, String> {
    state.set_incognito_mode(enabled).await
}

#[tauri::command]
async fn fetch_lyrics(
    state: State<'_, SharedEngine>,
    track: Track,
) -> Result<LyricsResult, String> {
    state.fetch_lyrics(track).await
}

#[tauri::command]
async fn get_settings(state: State<'_, SharedEngine>) -> Result<AppSettings, String> {
    state.get_settings().await
}

#[tauri::command]
async fn update_settings(
    state: State<'_, SharedEngine>,
    settings: AppSettings,
    nvidia_api_key: Option<String>,
) -> Result<AppSettings, String> {
    state.update_settings(settings, nvidia_api_key).await
}

#[tauri::command]
async fn clear_nvidia_api_key(state: State<'_, SharedEngine>) -> Result<AppSettings, String> {
    state.clear_nvidia_api_key().await
}

#[tauri::command]
async fn get_transparency_snapshot(
    state: State<'_, SharedEngine>,
) -> Result<TransparencySnapshot, String> {
    state.get_transparency_snapshot().await
}

#[tauri::command]
async fn clear_audio_cache(state: State<'_, SharedEngine>) -> Result<(), String> {
    state.clear_audio_cache().await
}

#[tauri::command]
async fn clear_listening_history(state: State<'_, SharedEngine>) -> Result<(), String> {
    state.clear_listening_history().await
}

#[tauri::command]
async fn clear_library_data(state: State<'_, SharedEngine>) -> Result<(), String> {
    state.clear_library_data().await
}

#[tauri::command]
async fn factory_reset_app(
    state: State<'_, SharedEngine>,
) -> Result<(AppSettings, PlaybackState), String> {
    state.factory_reset_app().await
}

#[tauri::command]
async fn ai_test_connection(state: State<'_, SharedEngine>) -> Result<String, String> {
    state.ai_test_connection().await
}

#[tauri::command]
async fn ai_generate_playlist(
    state: State<'_, SharedEngine>,
    prompt: String,
) -> Result<AiPlaylistResponse, String> {
    state.ai_generate_playlist(prompt).await
}

#[tauri::command]
async fn ai_suggest_next(
    state: State<'_, SharedEngine>,
    count: Option<usize>,
) -> Result<Vec<Track>, String> {
    state.ai_suggest_next(count).await
}

#[tauri::command]
async fn ai_analyze_lyrics(
    state: State<'_, SharedEngine>,
    track: Track,
    lyrics: String,
    target_language: Option<String>,
) -> Result<String, String> {
    state
        .ai_analyze_lyrics(track, lyrics, target_language)
        .await
}

#[tauri::command]
async fn get_app_version(state: State<'_, SharedEngine>) -> Result<String, String> {
    Ok(state.get_app_version())
}

#[tauri::command]
async fn check_for_update(state: State<'_, SharedEngine>) -> Result<UpdateInfo, String> {
    state.check_for_update().await
}

#[tauri::command]
async fn desktop_check_update(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    pending: State<'_, PendingDesktopUpdate>,
    manifest_url: Option<String>,
) -> Result<Option<DesktopUpdateMetadata>, String> {
    *lock_unpoisoned(&pending) = None;
    #[cfg(debug_assertions)]
    {
        let _ = (app, engine, manifest_url);
        tracing::info!("skipping desktop_check_update in debug build");
        return Ok(None);
    }
    #[cfg(not(debug_assertions))]
    {
        let normalized = manifest_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let Some(update) =
            resolve_desktop_update(&app, normalized.as_deref(), Duration::from_secs(15)).await?
        else {
            return Ok(None);
        };

        let channel = engine.get_settings().await?.update_channel;
        if !is_applicable_desktop_update(&update.current_version, &update.version, channel) {
            tracing::info!(
                current = %update.current_version,
                candidate = %update.version,
                ?channel,
                "ignoring non-applicable desktop update manifest"
            );
            return Ok(None);
        }

        let meta = DesktopUpdateMetadata {
            current_version: update.current_version.clone(),
            version: update.version.clone(),
            body: update.body.clone(),
            date: update.date.map(|d| {
                format_offset_datetime_rfc3339(
                    d.year(),
                    d.month() as u8,
                    d.day(),
                    d.hour(),
                    d.minute(),
                    d.second(),
                    d.offset().whole_seconds(),
                )
            }),
        };
        *lock_unpoisoned(&pending) = Some((normalized, update));
        Ok(Some(meta))
    }
}

#[tauri::command]
async fn desktop_install_update(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    pending: State<'_, PendingDesktopUpdate>,
    on_event: Channel<DesktopDownloadEvent>,
    manifest_url: Option<String>,
) -> Result<(), String> {
    #[cfg(debug_assertions)]
    {
        let _ = (app, engine, pending, on_event, manifest_url);
        return Err("In-app auto-update is disabled in development builds.".to_string());
    }
    #[cfg(not(debug_assertions))]
    {
        let normalized = manifest_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let cached = {
            let mut guard = lock_unpoisoned(&pending);
            match guard.take() {
                Some((cached_url, update)) if cached_url == normalized => Some(update),
                _ => None,
            }
        };

        let mut update = match cached {
            Some(u) => u,
            None => {
                let fresh =
                    resolve_desktop_update(&app, normalized.as_deref(), Duration::from_secs(15))
                        .await?
                        .ok_or_else(|| {
                            "No installable update was found for this platform.".to_string()
                        })?;
                let channel = engine.get_settings().await?.update_channel;
                if !is_applicable_desktop_update(&fresh.current_version, &fresh.version, channel) {
                    return Err(
                        "Update is not applicable for the current version or channel.".to_string(),
                    );
                }
                fresh
            }
        };
        update.timeout = Some(Duration::from_secs(180));

        let mut first_chunk = true;
        let res = update
            .download_and_install(
                |chunk_length, content_length| {
                    if first_chunk {
                        first_chunk = false;
                        let _ = on_event.send(DesktopDownloadEvent::Started { content_length });
                    }
                    let _ = on_event.send(DesktopDownloadEvent::Progress { chunk_length });
                },
                || {
                    let _ = on_event.send(DesktopDownloadEvent::Finished);
                },
            )
            .await;

        if let Err(err) = res {
            return Err(err.to_string());
        }
        Ok(())
    }
}

pub fn run() {
    init_logging();

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(|window, event| {
            if window.label() == "main"
                && matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                )
            {
                if let Some(shutdown) = window.app_handle().try_state::<ShutdownState>() {
                    shutdown.meter_stop.store(true, Ordering::Relaxed);
                    shutdown.sink.shutdown_media_keys();
                }
                if let Some(bg) = window.app_handle().get_webview_window("tunify-bg") {
                    let _ = bg.destroy();
                }
            }
        })
        .setup(|app| {
            let app_handle = app.handle().clone();
            let data_dir = app.path().app_data_dir()?;
            let cache_dir = app.path().app_cache_dir()?;

            match acquire_single_instance_lock(&data_dir) {
                Ok(Some(guard)) => {
                    app.manage(guard);
                }
                Ok(None) => {
                    tracing::warn!("Another Tunify instance is already running; exiting");
                    std::process::exit(0);
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to acquire single-instance lock; continuing");
                }
            }

            let (engine_tx, mut engine_rx) = tokio::sync::mpsc::unbounded_channel::<EngineEvent>();
            let player = DesktopPlayer::spawn(move |ev| {
                let _ = engine_tx.send(ev);
            });
            let meter_player = player.clone();

            let audio_backend = Arc::new(DesktopAudioBackend::new(app_handle.clone(), player));
            let sink = Arc::new(TauriSink::new(app_handle.clone()));
            let meter_stop = Arc::new(AtomicBool::new(false));

            let engine = tauri::async_runtime::block_on(TunifyEngine::initialize(
                &data_dir,
                &cache_dir,
                env!("CARGO_PKG_VERSION").to_string(),
                audio_backend.clone(),
                sink.clone(),
            ))?;
            audio_backend.set_proxy(engine.proxy.clone());

            let mk_engine = engine.clone();
            let bridge = bind_window_media_keys(&app_handle, move |event| {
                let eng = mk_engine.clone();
                tauri::async_runtime::spawn(async move {
                    match event {
                        MediaControlEvent::Play => eng.handle_media_action("play").await,
                        MediaControlEvent::Pause => eng.handle_media_action("pause").await,
                        MediaControlEvent::Toggle => eng.handle_media_action("toggle").await,
                        MediaControlEvent::Next => eng.handle_media_action("next").await,
                        MediaControlEvent::Previous => eng.handle_media_action("previous").await,
                        _ => {}
                    }
                });
            });
            sink.set_media_keys(bridge);

            {
                let ev_engine = engine.clone();
                tauri::async_runtime::spawn(async move {
                    while let Some(ev) = engine_rx.recv().await {
                        match ev {
                            EngineEvent::TrackEnded => ev_engine.handle_track_ended().await,
                            EngineEvent::Error(msg) => ev_engine.set_playback_error(msg),
                        }
                    }
                });
            }

            {
                let meter_sink = sink.clone();
                let meter_stop_flag = meter_stop.clone();
                tauri::async_runtime::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_millis(33));
                    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    let mut was_active = false;
                    loop {
                        interval.tick().await;
                        if meter_stop_flag.load(Ordering::Relaxed) {
                            break;
                        }
                        if meter_player.is_playing() {
                            let lvl = meter_player.audio_level();
                            meter_sink.emit_audio_level(&AudioLevelPayload {
                                level: lvl.level,
                                bass: lvl.bass,
                                peak: lvl.peak,
                                bands: lvl.bands.to_vec(),
                            });
                            was_active = true;
                        } else if was_active {
                            meter_sink.emit_audio_level(&AudioLevelPayload {
                                level: 0.0,
                                bass: 0.0,
                                peak: 0.0,
                                bands: Vec::new(),
                            });
                            was_active = false;
                        }
                    }
                });
            }

            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.set_icon(tauri::include_image!("./icons/128x128.png"));
            }

            {
                let bg_js = include_str!("bg_worker.js")
                    .replace("__TUNIFY_PROXY_BASE__", &engine.get_proxy_base_url());
                let bg_injected = Arc::new(AtomicBool::new(false));
                let bg_url: tauri::Url = BG_WORKER_URL.parse()?;
                let _bg_win = tauri::WebviewWindowBuilder::new(
                    &app_handle,
                    "tunify-bg",
                    tauri::WebviewUrl::External(bg_url),
                )
                .title("tunify-bg")
                .visible(false)
                .skip_taskbar(true)
                .focused(false)
                .on_page_load(move |window, payload| {
                    tracing::info!(event = ?payload.event(), url = %payload.url(), "tunify-bg page load");
                    match payload.event() {
                        tauri::webview::PageLoadEvent::Started => {
                            bg_injected.store(false, Ordering::SeqCst);
                        }
                        tauri::webview::PageLoadEvent::Finished => {
                            if payload.url().host_str() == Some("www.youtube.com")
                                && !bg_injected.swap(true, Ordering::SeqCst)
                            {
                                if let Err(err) = window.eval(&bg_js) {
                                    bg_injected.store(false, Ordering::SeqCst);
                                    tracing::error!(error = %err, "failed to eval bg_worker.js");
                                }
                            }
                        }
                    }
                })
                .build()?;
            }

            app.manage(ShutdownState { meter_stop, sink });
            app.manage(engine);
            app.manage(PendingDesktopUpdate::new(None));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            search_music,
            get_search_suggestions,
            get_proxy_base_url,
            mint_po_token,
            extract_watch_sabr,
            sabr_fetch,
            get_home_recommendations,
            get_track_radio,
            import_youtube_playlist,
            import_spotify_playlist,
            import_spotify_csv,
            sync_spotify_playlist,
            play_track,
            replace_queue_preserving_current,
            commit_ingested_track,
            report_playback_error,
            toggle_play_pause,
            next_track,
            previous_track,
            seek_to,
            set_volume,
            toggle_shuffle,
            cycle_repeat,
            enqueue_track,
            remove_from_queue,
            move_queue_item,
            clear_queue,
            get_playback_state,
            set_incognito_mode,
            toggle_like,
            list_liked_tracks,
            list_history,
            list_playlists,
            create_playlist,
            delete_playlist,
            get_playlist_detail,
            add_track_to_playlist,
            remove_track_from_playlist,
            replace_playlist_track,
            export_library_json,
            import_library_json,
            fetch_lyrics,
            get_settings,
            update_settings,
            clear_nvidia_api_key,
            get_transparency_snapshot,
            clear_audio_cache,
            clear_listening_history,
            clear_library_data,
            factory_reset_app,
            ai_test_connection,
            ai_generate_playlist,
            ai_suggest_next,
            ai_analyze_lyrics,
            get_app_version,
            check_for_update,
            desktop_check_update,
            desktop_install_update,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        tracing::error!(error = %err, "error while running Tunify");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_url_allows_only_exact_trusted_https_origins() {
        assert!(
            is_allowed_manifest_url(
                "https://github.com/GokulAnand14/Tunify/releases/latest/download/latest.json"
            )
            .is_ok()
        );
        assert!(
            is_allowed_manifest_url(
                "https://github.com/gokulanand14/tunify/releases/download/v1.5.0/latest.json"
            )
            .is_ok()
        );
        assert!(is_allowed_manifest_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/123/latest.json"
        )
        .is_ok());
        assert!(is_allowed_manifest_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123/latest.json"
        )
        .is_ok());

        // Untrusted repo, path traversal, and subdomain wildcards
        assert!(
            is_allowed_manifest_url(
                "https://github.com/attacker/tunify/releases/latest/download/latest.json"
            )
            .is_err()
        );
        assert!(
            is_allowed_manifest_url(
                "https://github.com/GokulAnand14/Tunify/../attacker/repo/releases/latest.json"
            )
            .is_err()
        );
        assert!(
            is_allowed_manifest_url(
                "https://evil.github.com/GokulAnand14/Tunify/releases/latest.json"
            )
            .is_err()
        );
        assert!(is_allowed_manifest_url("https://evil.githubusercontent.com/latest.json").is_err());

        // Non-HTTPS, userinfo, and custom ports
        assert!(
            is_allowed_manifest_url(
                "http://github.com/GokulAnand14/Tunify/releases/latest/download/latest.json"
            )
            .is_err()
        );
        assert!(
            is_allowed_manifest_url(
                "https://user:pass@github.com/GokulAnand14/Tunify/releases/latest.json"
            )
            .is_err()
        );
        assert!(
            is_allowed_manifest_url(
                "https://user@release-assets.githubusercontent.com/latest.json"
            )
            .is_err()
        );
        assert!(
            is_allowed_manifest_url(
                "https://github.com:8443/GokulAnand14/Tunify/releases/latest.json"
            )
            .is_err()
        );
        assert!(
            is_allowed_manifest_url("https://objects.githubusercontent.com:444/latest.json")
                .is_err()
        );
    }

    #[test]
    fn desktop_update_applicability_checks_downgrade_and_channel() {
        assert!(is_applicable_desktop_update(
            "1.5.0",
            "1.5.1",
            UpdateChannel::Stable
        ));
        assert!(!is_applicable_desktop_update(
            "1.5.0",
            "1.5.0",
            UpdateChannel::Stable
        ));
        assert!(!is_applicable_desktop_update(
            "1.5.0",
            "1.4.9",
            UpdateChannel::Beta
        ));
        assert!(!is_applicable_desktop_update(
            "1.5.0",
            "1.6.0-beta.1",
            UpdateChannel::Stable
        ));
        assert!(is_applicable_desktop_update(
            "1.5.0",
            "1.6.0-beta.1",
            UpdateChannel::Beta
        ));
        assert!(is_applicable_desktop_update(
            "1.5.0",
            "1.6.0+build-1",
            UpdateChannel::Stable
        ));
    }

    #[test]
    fn formats_offset_datetime_as_rfc3339() {
        assert_eq!(
            format_offset_datetime_rfc3339(2026, 12, 3, 12, 5, 9, 0),
            "2026-12-03T12:05:09Z"
        );
        assert_eq!(
            format_offset_datetime_rfc3339(2026, 12, 3, 17, 35, 9, 5 * 3600 + 30 * 60),
            "2026-12-03T17:35:09+05:30"
        );
        assert_eq!(
            format_offset_datetime_rfc3339(2026, 12, 3, 7, 5, 9, -5 * 3600),
            "2026-12-03T07:05:09-05:00"
        );
    }

    #[test]
    fn rotating_file_writer_truncates_when_limit_exceeded() {
        let dir = std::env::temp_dir().join(format!("tunify-log-test-{}", std::process::id()));
        let path = dir.join("tunify.log");
        let _ = std::fs::remove_dir_all(&dir);

        let writer = RotatingFileWriter::open(&path, 16).unwrap();
        {
            use tracing_subscriber::fmt::MakeWriter;
            let mut w = writer.make_writer();
            w.write_all(b"0123456789").unwrap();
            w.write_all(b"abcdefgh").unwrap();
            w.flush().unwrap();
        }
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content, "abcdefgh");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
