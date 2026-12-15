mod media_keys;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use media_keys::{MediaKeyBridge, bind_window_media_keys};
use souvlaki::MediaControlEvent;
use tauri::{AppHandle, Emitter, Manager, State};
use tunify_audio::LocalProxyServer;
use tunify_audio::desktop::{DesktopPlayer, EngineEvent};
use tunify_backend::engine::{AUDIO_LEVEL_EVENT, PLAYBACK_EVENT, SABR_REQUIRED_EVENT};
use tunify_backend::{
    AiPlaylistResponse, AudioBackend, AudioLevelPayload, BackendSink, SabrRequiredPayload,
    TunifyEngine, UpdateInfo,
};
use tunify_core::{
    AppSettings, LyricsResult, PlaybackDispatch, PlaybackState, Playlist, PlaylistDetail,
    SearchSuggestions, SpotifyImportResult, Track, TransparencySnapshot,
};

type SharedEngine = Arc<TunifyEngine>;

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
        *self.media_keys.lock().expect("media_keys mutex poisoned") = bridge;
    }
}

impl BackendSink for TauriSink {
    fn emit_playback(&self, state: &PlaybackState) {
        let _ = self.app.emit(PLAYBACK_EVENT, state);
        if let Some(bridge) = self
            .media_keys
            .lock()
            .expect("media_keys mutex poisoned")
            .as_ref()
        {
            bridge.sync(state);
        }
    }

    fn emit_sabr_required(&self, payload: &SabrRequiredPayload) {
        let _ = self.app.emit(SABR_REQUIRED_EVENT, payload);
    }

    fn emit_audio_level(&self, payload: &AudioLevelPayload) {
        let _ = self.app.emit(AUDIO_LEVEL_EVENT, payload);
    }
}

struct DesktopAudioBackend {
    app: AppHandle,
    player: DesktopPlayer,
    proxy: Mutex<Option<LocalProxyServer>>,
    bg_req_seq: AtomicU64,
}

impl DesktopAudioBackend {
    fn new(app: AppHandle, player: DesktopPlayer) -> Self {
        Self {
            app,
            player,
            proxy: Mutex::new(None),
            bg_req_seq: AtomicU64::new(0),
        }
    }

    fn set_proxy(&self, proxy: LocalProxyServer) {
        *self.proxy.lock().expect("proxy mutex poisoned") = Some(proxy);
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

    fn position_secs(&self) -> f64 {
        self.player.position_secs()
    }

    fn mint_po_token<'a>(
        &'a self,
        video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let proxy = self
                .proxy
                .lock()
                .expect("proxy mutex poisoned")
                .clone()
                .ok_or_else(|| "Proxy server unavailable".to_string())?;

            if proxy.wait_bg_ready(Duration::from_secs(18)).await.is_err() {
                proxy.reset_bg_ready();
                if let Some(win) = self.app.get_webview_window("tunify-bg") {
                    let _ = win.eval("window.__tunifyReinit && window.__tunifyReinit()");
                }
                proxy.wait_bg_ready(Duration::from_secs(18)).await?;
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

            match tokio::time::timeout(Duration::from_secs(12), rx).await {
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
async fn mobile_sync_audio(
    state: State<'_, SharedEngine>,
    position_secs: Option<f64>,
    duration_secs: Option<f64>,
    ended: Option<bool>,
) -> Result<PlaybackState, String> {
    state
        .mobile_sync_audio(position_secs, duration_secs, ended)
        .await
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

pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                "tunify_app_lib=info,tunify_backend=info,tunify_audio=info,tunify_yt=info".into()
            }),
        )
        .try_init();

    tauri::Builder::default()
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
                if let Some(bg) = window.app_handle().get_webview_window("tunify-bg") {
                    let _ = bg.destroy();
                }
            }
        })
        .setup(|app| {
            let app_handle = app.handle().clone();
            let data_dir = app.path().app_data_dir()?;
            let cache_dir = app.path().app_cache_dir()?;

            let (engine_tx, mut engine_rx) = tokio::sync::mpsc::unbounded_channel::<EngineEvent>();
            let player = DesktopPlayer::spawn(move |ev| {
                let _ = engine_tx.send(ev);
            });
            let meter_player = player.clone();

            let audio_backend = Arc::new(DesktopAudioBackend::new(app_handle.clone(), player));
            let sink = Arc::new(TauriSink::new(app_handle.clone()));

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
                tauri::async_runtime::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_millis(33));
                    let mut was_active = false;
                    loop {
                        interval.tick().await;
                        if meter_player.is_playing() {
                            let lvl = meter_player.audio_level();
                            meter_sink.emit_audio_level(&AudioLevelPayload {
                                level: lvl.level,
                                bass: lvl.bass,
                                peak: lvl.peak,
                            });
                            was_active = true;
                        } else if was_active {
                            meter_sink.emit_audio_level(&AudioLevelPayload {
                                level: 0.0,
                                bass: 0.0,
                                peak: 0.0,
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
                let bg_eval_once = Arc::new(AtomicBool::new(false));
                let bg_url: tauri::Url = "https://www.youtube.com/robots.txt".parse()?;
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
                    if payload.event() == tauri::webview::PageLoadEvent::Finished
                        && !bg_eval_once.swap(true, Ordering::SeqCst)
                    {
                        if let Err(err) = window.eval(&bg_js) {
                            tracing::error!(error = %err, "failed to eval bg_worker.js");
                        }
                    }
                })
                .build()?;
            }

            app.manage(engine);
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
            mobile_sync_audio,
            toggle_like,
            list_liked_tracks,
            list_history,
            list_playlists,
            create_playlist,
            delete_playlist,
            get_playlist_detail,
            add_track_to_playlist,
            remove_track_from_playlist,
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tunify");
}
