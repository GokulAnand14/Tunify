mod media_keys;
mod updater;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tunify_ai::NvidiaNimClient;
use tunify_audio::{AudioCache, LocalProxyServer};
#[cfg(any(target_os = "android", target_os = "ios"))]
use tunify_audio::StreamTarget;
use tunify_core::{
    AiPlaylistSuggestion, AppSettings, AudioQuality, Database, LibraryExport, LyricsResult,
    PlaybackDispatch, PlaybackState, PlaybackStatus, Playlist, PlaylistDetail, QueueManager,
    SearchSuggestions, StreamInfo, Track, TransparencySnapshot,
};
use tunify_lyrics::LyricsClient;
use tunify_yt::YouTubeClient;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use media_keys::desktop::{MediaKeyBridge, bind_window_media_keys};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use souvlaki::MediaControlEvent;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tunify_audio::desktop::{DesktopPlayer, EngineEvent};
#[cfg(any(target_os = "android", target_os = "ios"))]
use tunify_audio::mobile::{MobilePlayer, MobilePlayerDirective};

const PLAYBACK_EVENT: &str = "tunify://playback-state";
const SABR_REQUIRED_EVENT: &str = "tunify://sabr-required";
const AUDIO_LEVEL_EVENT: &str = "tunify://audio-level";

#[derive(Debug, Clone, Serialize)]
struct AudioLevelPayload {
    level: f32,
    bass: f32,
    peak: f32,
}

#[derive(Debug, Clone, Serialize)]
struct SabrRequiredPayload {
    track: Track,
    proxy_base_url: String,
    quality: AudioQuality,
}

#[derive(Debug, Serialize)]
pub struct AiPlaylistResponse {
    pub suggestion: AiPlaylistSuggestion,
    pub tracks: Vec<Track>,
}

struct TunifyAppState {
    db: Database,
    yt: YouTubeClient,
    lyrics: LyricsClient,
    ai: NvidiaNimClient,
    cache: AudioCache,
    proxy: LocalProxyServer,
    queue: Mutex<QueueManager>,
    playback: Mutex<PlaybackState>,
    incognito: AtomicBool,
    sponsor_skipped: AtomicU64,
    bg_req_seq: AtomicU64,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    player: DesktopPlayer,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    media_keys: Mutex<Option<MediaKeyBridge>>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    mobile_player: MobilePlayer,
}

impl TunifyAppState {
    fn is_incognito(&self) -> bool {
        self.incognito.load(Ordering::Relaxed)
    }
}

type SharedState = Arc<TunifyAppState>;

fn map_err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn emit_playback(app: &AppHandle, state: &TunifyAppState) {
    let snap = state
        .playback
        .lock()
        .expect("playback mutex poisoned")
        .clone();
    let _ = app.emit(PLAYBACK_EVENT, &snap);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(bridge) = state
        .media_keys
        .lock()
        .expect("media_keys mutex poisoned")
        .as_ref()
    {
        bridge.sync(&snap);
    }
}

fn infer_codec_from_ext(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "webm" | "ogg" => "opus",
        "mp3" => "mp3",
        "flac" => "flac",
        _ => "mp4a.40.2 (AAC)",
    }
}

fn spawn_sponsorblock_lookup(app: AppHandle, state: Arc<TunifyAppState>, video_id: String) {
    tauri::async_runtime::spawn(async move {
        let segments = state.yt.fetch_sponsorblock_segments(&video_id).await;
        if segments.is_empty() {
            return;
        }
        let updated = {
            let mut pb = state.playback.lock().expect("playback mutex poisoned");
            if pb.current_track.as_ref().map(|t| t.id.as_str()) == Some(video_id.as_str()) {
                if let Some(ref mut si) = pb.stream_info {
                    si.sponsorblock_segments = segments;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if updated {
            emit_playback(&app, &state);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn finalize_started_playback(
    app: &AppHandle,
    state: &SharedState,
    track: &Track,
    decoded_secs: Option<f64>,
    stream_info: StreamInfo,
    sponsorblock_enabled: bool,
) -> PlaybackState {
    let mut effective_track = track.clone();
    let effective_duration = if track.duration_secs > 0 {
        track.duration_secs as f64
    } else if let Some(secs) = decoded_secs {
        effective_track.duration_secs = secs.round() as u64;
        secs
    } else {
        0.0
    };

    if !state.is_incognito() {
        let _ = state.db.record_play(&effective_track);
    }

    let (mut queue_snapshot, queue_index) = {
        let q = state.queue.lock().expect("queue mutex poisoned");
        (q.tracks().to_vec(), q.current_index())
    };
    if let Some(idx) = queue_index {
        if let Some(item) = queue_snapshot.get_mut(idx) {
            if item.duration_secs == 0 && effective_track.duration_secs > 0 {
                item.duration_secs = effective_track.duration_secs;
            }
        }
    }

    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.status = PlaybackStatus::Playing;
        pb.current_track = Some(effective_track);
        pb.stream_info = Some(stream_info);
        pb.position_secs = 0.0;
        pb.duration_secs = effective_duration;
        pb.queue = queue_snapshot;
        pb.queue_index = queue_index;
        pb.error = None;
        pb.clone()
    };
    emit_playback(app, state);

    if sponsorblock_enabled {
        spawn_sponsorblock_lookup(app.clone(), state.clone(), track.id.clone());
    }

    snap
}

enum PlaybackAudioSource {
    CachedFile(PathBuf),
    EphemeralBytes(Vec<u8>),
}

#[allow(clippy::too_many_arguments)]
fn start_resolved_playback(
    app: &AppHandle,
    state: &SharedState,
    track: &Track,
    audio_source: PlaybackAudioSource,
    codec: String,
    bitrate_kbps: u32,
    source_host: String,
    loudness_db: Option<f32>,
    sponsorblock_enabled: bool,
) -> Result<PlaybackState, String> {
    let proxy_url = format!("{}/stream/{}", state.proxy.base_url(), track.id);
    let (cached, cache_path) = match &audio_source {
        PlaybackAudioSource::CachedFile(path) => (true, Some(path.to_string_lossy().to_string())),
        PlaybackAudioSource::EphemeralBytes(_) => (false, None),
    };

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let volume = state
        .playback
        .lock()
        .expect("playback mutex poisoned")
        .volume;

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let decoded_secs = match audio_source {
        PlaybackAudioSource::CachedFile(path) => state.player.load_and_play(path, volume, loudness_db),
        PlaybackAudioSource::EphemeralBytes(bytes) => {
            state.player.load_and_play_bytes(bytes, volume, loudness_db)
        }
    }
    .map_err(|e| {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.status = PlaybackStatus::Error;
        pb.error = Some(e.to_string());
        e.to_string()
    })?;

    #[cfg(any(target_os = "android", target_os = "ios"))]
    let decoded_secs: Option<f64> = {
        let _ = (audio_source, loudness_db);
        let volume = state
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .volume;
        state.mobile_player.load_url(proxy_url.clone(), volume);
        None
    };

    let stream_info = StreamInfo {
        video_id: track.id.clone(),
        codec,
        bitrate_kbps,
        sample_rate_hz: Some(44_100),
        source_host,
        proxy_url,
        cached,
        cache_path,
        sponsorblock_segments: Vec::new(),
    };

    Ok(finalize_started_playback(
        app,
        state,
        track,
        decoded_secs,
        stream_info,
        sponsorblock_enabled,
    ))
}

async fn play_track_internal(
    app: &AppHandle,
    state: &SharedState,
    track: Track,
    emit_sabr_event: bool,
) -> Result<PlaybackDispatch, String> {
    let settings = state.db.load_settings().map_err(map_err)?;
    let (queue_snapshot, queue_index) = {
        let q = state.queue.lock().expect("queue mutex poisoned");
        (q.tracks().to_vec(), q.current_index())
    };

    state.proxy.clear_ephemeral().await;

    if let Some(cached_path) = state.cache.find_cached(&track.id) {
        let codec = infer_codec_from_ext(&cached_path).to_string();
        let snap = match start_resolved_playback(
            app,
            state,
            &track,
            PlaybackAudioSource::CachedFile(cached_path),
            codec,
            128,
            "local-cache".to_string(),
            None,
            settings.sponsorblock_enabled,
        ) {
            Ok(s) => s,
            Err(err) => {
                emit_playback(app, state);
                return Err(err);
            }
        };
        return Ok(PlaybackDispatch {
            state: snap,
            needs_sabr: false,
            proxy_base_url: state.proxy.base_url(),
            quality: settings.preferred_audio_quality,
        });
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    state.player.stop();
    #[cfg(any(target_os = "android", target_os = "ios"))]
    state.mobile_player.stop();

    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.status = PlaybackStatus::Loading;
        pb.current_track = Some(track.clone());
        pb.stream_info = None;
        pb.position_secs = 0.0;
        pb.duration_secs = track.duration_secs as f64;
        pb.error = None;
        pb.queue = queue_snapshot;
        pb.queue_index = queue_index;
        pb.clone()
    };
    emit_playback(app, state);

    #[cfg(any(target_os = "android", target_os = "ios"))]
    match tokio::time::timeout(
        Duration::from_secs(6),
        state.yt.resolve_audio_stream(
            &track.id,
            settings.preferred_audio_quality,
            settings.sponsorblock_enabled,
        ),
    )
    .await
    {
        Ok(Ok(resolved)) => {
            tracing::info!(
                video_id = %track.id,
                codec = %resolved.codec,
                format = %resolved.format,
                host = %resolved.source_host,
                "resolved direct mobile stream"
            );
            if state.proxy.probe_stream_url(&resolved.stream_url).await {
                let still_active = state
                    .playback
                    .lock()
                    .expect("playback mutex poisoned")
                    .current_track
                    .as_ref()
                    .map(|t| t.id.as_str())
                    == Some(track.id.as_str());
                if !still_active {
                    return Ok(PlaybackDispatch {
                        state: state
                            .playback
                            .lock()
                            .expect("playback mutex poisoned")
                            .clone(),
                        needs_sabr: false,
                        proxy_base_url: state.proxy.base_url(),
                        quality: settings.preferred_audio_quality,
                    });
                }

                let proxy_url = state
                    .proxy
                    .register_target(StreamTarget {
                        video_id: track.id.clone(),
                        upstream_url: resolved.stream_url.clone(),
                        format: resolved.format.clone(),
                    })
                    .await;

                if !state.is_incognito() {
                    let bg_cache = state.cache.clone();
                    let bg_id = track.id.clone();
                    let bg_fmt = resolved.format.clone();
                    let bg_url = resolved.stream_url.clone();
                    let bg_max_mb = settings.cache_max_mb;
                    tauri::async_runtime::spawn(async move {
                        if let Err(err) = bg_cache
                            .ensure_cached(&bg_id, &bg_fmt, &bg_url, bg_max_mb)
                            .await
                        {
                            tracing::warn!(video_id = %bg_id, error = %err, "background cache failed");
                        }
                    });
                }

                let volume = state
                    .playback
                    .lock()
                    .expect("playback mutex poisoned")
                    .volume;
                state.mobile_player.load_url(proxy_url.clone(), volume);

                let stream_info = StreamInfo {
                    video_id: track.id.clone(),
                    codec: resolved.codec,
                    bitrate_kbps: resolved.bitrate_kbps,
                    sample_rate_hz: Some(44_100),
                    source_host: resolved.source_host,
                    proxy_url,
                    cached: false,
                    cache_path: None,
                    sponsorblock_segments: resolved.sponsorblock_segments,
                };
                let started = finalize_started_playback(
                    app,
                    state,
                    &track,
                    None,
                    stream_info,
                    false,
                );
                return Ok(PlaybackDispatch {
                    state: started,
                    needs_sabr: false,
                    proxy_base_url: state.proxy.base_url(),
                    quality: settings.preferred_audio_quality,
                });
            }
            tracing::warn!(video_id = %track.id, "direct stream probe failed, falling back to SABR");
        }
        Ok(Err(err)) => {
            tracing::warn!(video_id = %track.id, error = %err, "resolve_audio_stream failed, falling back to SABR");
        }
        Err(_) => {
            tracing::warn!(video_id = %track.id, "resolve_audio_stream timed out, falling back to SABR");
        }
    }

    let proxy_base_url = state.proxy.base_url();
    if emit_sabr_event {
        let _ = app.emit(
            SABR_REQUIRED_EVENT,
            SabrRequiredPayload {
                track,
                proxy_base_url: proxy_base_url.clone(),
                quality: settings.preferred_audio_quality,
            },
        );
    }

    Ok(PlaybackDispatch {
        state: snap,
        needs_sabr: true,
        proxy_base_url,
        quality: settings.preferred_audio_quality,
    })
}

async fn advance_queue(
    app: &AppHandle,
    state: &SharedState,
    manual_skip: bool,
    emit_sabr_event: bool,
) -> Result<PlaybackDispatch, String> {
    let next = {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        q.next(manual_skip).cloned()
    };
    let settings = state.db.load_settings().map_err(map_err)?;
    if let Some(track) = next {
        play_track_internal(app, state, track, emit_sabr_event).await
    } else {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        state.player.stop();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        state.mobile_player.stop();

        let snap = {
            let mut pb = state.playback.lock().expect("playback mutex poisoned");
            pb.status = PlaybackStatus::Stopped;
            pb.position_secs = 0.0;
            pb.queue_index = None;
            pb.clone()
        };
        emit_playback(app, state);
        Ok(PlaybackDispatch {
            state: snap,
            needs_sabr: false,
            proxy_base_url: state.proxy.base_url(),
            quality: settings.preferred_audio_quality,
        })
    }
}

#[tauri::command]
async fn search_music(state: State<'_, SharedState>, query: String) -> Result<Vec<Track>, String> {
    state.yt.search_tracks(&query).await.map_err(map_err)
}

#[tauri::command]
async fn get_search_suggestions(
    state: State<'_, SharedState>,
    query: String,
) -> Result<SearchSuggestions, String> {
    state.yt.search_suggestions(&query).await.map_err(map_err)
}

#[tauri::command]
async fn get_proxy_base_url(state: State<'_, SharedState>) -> Result<String, String> {
    Ok(state.proxy.base_url())
}

#[tauri::command]
async fn mint_po_token(
    app: AppHandle,
    state: State<'_, SharedState>,
    video_id: String,
) -> Result<String, String> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (app, state, video_id);
        return Err("WebPO minting helper is not yet implemented on mobile".to_string());
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if state
            .proxy
            .wait_bg_ready(Duration::from_secs(18))
            .await
            .is_err()
        {
            state.proxy.reset_bg_ready();
            if let Some(win) = app.get_webview_window("tunify-bg") {
                let _ = win.eval("window.__tunifyReinit && window.__tunifyReinit()");
            }
            state.proxy.wait_bg_ready(Duration::from_secs(18)).await?;
        }

        let Some(bg_win) = app.get_webview_window("tunify-bg") else {
            return Err("BotGuard helper window is unavailable".to_string());
        };

        let seq = state.bg_req_seq.fetch_add(1, Ordering::Relaxed);
        let req_id = format!("po-{seq}");
        let rx = state.proxy.register_bg_mint(req_id.clone());

        let req_json = serde_json::to_string(&req_id).map_err(map_err)?;
        let vid_json = serde_json::to_string(&video_id).map_err(map_err)?;
        let js = format!("window.__tunifyMint && window.__tunifyMint({req_json}, {vid_json});");
        if let Err(err) = bg_win.eval(&js) {
            state.proxy.drop_bg_mint(&req_id);
            return Err(format!("Failed to invoke BotGuard helper: {err}"));
        }

        match tokio::time::timeout(Duration::from_secs(12), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => {
                state.proxy.drop_bg_mint(&req_id);
                Err("BotGuard helper dropped response".to_string())
            }
            Err(_) => {
                state.proxy.drop_bg_mint(&req_id);
                Err("Timed out minting WebPO token".to_string())
            }
        }
    }
}

#[tauri::command]
async fn get_home_recommendations(state: State<'_, SharedState>) -> Result<Vec<Track>, String> {
    state.yt.home_charts().await.map_err(map_err)
}

#[tauri::command]
async fn get_track_radio(
    state: State<'_, SharedState>,
    video_id: String,
) -> Result<Vec<Track>, String> {
    state.yt.track_radio(&video_id).await.map_err(map_err)
}

#[tauri::command]
async fn import_youtube_playlist(
    state: State<'_, SharedState>,
    url_or_id: String,
    playlist_name: Option<String>,
) -> Result<PlaylistDetail, String> {
    let (yt_name, tracks) = state
        .yt
        .import_playlist(&url_or_id)
        .await
        .map_err(map_err)?;
    let final_name = playlist_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(yt_name);
    let created = state
        .db
        .create_playlist(&final_name, Some("Imported from YouTube"))
        .map_err(map_err)?;
    for track in &tracks {
        state
            .db
            .add_track_to_playlist(&created.id, track)
            .map_err(map_err)?;
    }
    state.db.get_playlist_detail(&created.id).map_err(map_err)
}

#[tauri::command]
async fn play_track(
    app: AppHandle,
    state: State<'_, SharedState>,
    track: Track,
    queue: Option<Vec<Track>>,
    start_index: Option<usize>,
) -> Result<PlaybackDispatch, String> {
    {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        if let Some(items) = queue {
            let idx = start_index.unwrap_or(0);
            q.set_queue(items, idx);
        } else {
            q.set_queue(vec![track.clone()], 0);
        }
    }
    play_track_internal(&app, state.inner(), track, false).await
}

#[tauri::command]
async fn replace_queue_preserving_current(
    app: AppHandle,
    state: State<'_, SharedState>,
    track: Track,
    upcoming: Vec<Track>,
) -> Result<PlaybackState, String> {
    let mut items = Vec::with_capacity(upcoming.len() + 1);
    items.push(track.clone());
    for item in upcoming {
        if item.id != track.id {
            items.push(item);
        }
    }

    let (tracks, idx) = {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        q.set_queue(items, 0);
        (q.tracks().to_vec(), q.current_index())
    };
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.queue = tracks;
        pb.queue_index = idx;
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn commit_ingested_track(
    app: AppHandle,
    state: State<'_, SharedState>,
    track: Track,
    codec: String,
    bitrate_kbps: u32,
    source_host: String,
    loudness_db: Option<f32>,
) -> Result<PlaybackState, String> {
    let still_active = state
        .playback
        .lock()
        .expect("playback mutex poisoned")
        .current_track
        .as_ref()
        .map(|t| t.id.as_str())
        == Some(track.id.as_str());
    if !still_active {
        return Ok(state
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .clone());
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let audio_source = if let Some((_ext, bytes)) = state.proxy.take_ephemeral(&track.id).await {
        Some(PlaybackAudioSource::EphemeralBytes(bytes.to_vec()))
    } else {
        state
            .cache
            .find_cached(&track.id)
            .map(PlaybackAudioSource::CachedFile)
    };

    #[cfg(any(target_os = "android", target_os = "ios"))]
    let audio_source = if state.proxy.has_ephemeral(&track.id).await {
        Some(PlaybackAudioSource::EphemeralBytes(Vec::new()))
    } else {
        state
            .cache
            .find_cached(&track.id)
            .map(PlaybackAudioSource::CachedFile)
    };

    let Some(audio_source) = audio_source else {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.status = PlaybackStatus::Error;
        pb.error = Some("Audio download did not reach local cache".to_string());
        let snap = pb.clone();
        drop(pb);
        emit_playback(&app, state.inner());
        return Ok(snap);
    };

    let settings = state.db.load_settings().map_err(map_err)?;
    match start_resolved_playback(
        &app,
        state.inner(),
        &track,
        audio_source,
        codec,
        bitrate_kbps,
        source_host,
        loudness_db,
        settings.sponsorblock_enabled,
    ) {
        Ok(snap) => Ok(snap),
        Err(err) => {
            emit_playback(&app, state.inner());
            Err(err)
        }
    }
}

#[tauri::command]
async fn report_playback_error(
    app: AppHandle,
    state: State<'_, SharedState>,
    track_id: String,
    message: String,
) -> Result<PlaybackState, String> {
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        if pb.current_track.as_ref().map(|t| t.id.as_str()) == Some(track_id.as_str()) {
            pb.status = PlaybackStatus::Error;
            pb.error = Some(message);
        }
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn toggle_play_pause(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<PlaybackState, String> {
    let current_status = state
        .playback
        .lock()
        .expect("playback mutex poisoned")
        .status;
    let snap = match current_status {
        PlaybackStatus::Playing => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            state.player.pause();
            #[cfg(any(target_os = "android", target_os = "ios"))]
            state.mobile_player.pause();
            let mut pb = state.playback.lock().expect("playback mutex poisoned");
            pb.status = PlaybackStatus::Paused;
            pb.clone()
        }
        PlaybackStatus::Paused => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            state.player.play();
            #[cfg(any(target_os = "android", target_os = "ios"))]
            state.mobile_player.play();
            let mut pb = state.playback.lock().expect("playback mutex poisoned");
            pb.status = PlaybackStatus::Playing;
            pb.clone()
        }
        _ => state
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .clone(),
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn next_track(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<PlaybackDispatch, String> {
    advance_queue(&app, state.inner(), true, false).await
}

#[tauri::command]
async fn previous_track(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<PlaybackDispatch, String> {
    let prev = {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        q.previous().cloned()
    };
    if let Some(track) = prev {
        play_track_internal(&app, state.inner(), track, false).await
    } else {
        let settings = state.db.load_settings().map_err(map_err)?;
        let snap = state
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .clone();
        Ok(PlaybackDispatch {
            state: snap,
            needs_sabr: false,
            proxy_base_url: state.proxy.base_url(),
            quality: settings.preferred_audio_quality,
        })
    }
}

#[tauri::command]
async fn seek_to(
    app: AppHandle,
    state: State<'_, SharedState>,
    position_secs: f64,
) -> Result<PlaybackState, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    state.player.seek(position_secs);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    state.mobile_player.seek(position_secs);

    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.position_secs = position_secs.max(0.0);
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn set_volume(
    app: AppHandle,
    state: State<'_, SharedState>,
    volume: f32,
) -> Result<PlaybackState, String> {
    let clamped = volume.clamp(0.0, 1.0);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    state.player.set_volume(clamped);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    state.mobile_player.set_volume(clamped);

    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.volume = clamped;
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn toggle_shuffle(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<PlaybackState, String> {
    let (shuffle, tracks, idx) = {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        let s = q.toggle_shuffle();
        (s, q.tracks().to_vec(), q.current_index())
    };
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.shuffle = shuffle;
        pb.queue = tracks;
        pb.queue_index = idx;
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn cycle_repeat(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<PlaybackState, String> {
    let repeat = state
        .queue
        .lock()
        .expect("queue mutex poisoned")
        .cycle_repeat();
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.repeat = repeat;
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn enqueue_track(
    app: AppHandle,
    state: State<'_, SharedState>,
    track: Track,
    play_next: bool,
) -> Result<PlaybackState, String> {
    let (tracks, idx) = {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        if play_next {
            q.enqueue_next(track);
        } else {
            q.enqueue(track);
        }
        (q.tracks().to_vec(), q.current_index())
    };
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.queue = tracks;
        pb.queue_index = idx;
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn remove_from_queue(
    app: AppHandle,
    state: State<'_, SharedState>,
    index: usize,
) -> Result<PlaybackState, String> {
    let (tracks, idx) = {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        q.remove_at(index);
        (q.tracks().to_vec(), q.current_index())
    };
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.queue = tracks;
        pb.queue_index = idx;
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn get_playback_state(state: State<'_, SharedState>) -> Result<PlaybackState, String> {
    Ok(state
        .playback
        .lock()
        .expect("playback mutex poisoned")
        .clone())
}

#[tauri::command]
async fn mobile_sync_audio(
    app: AppHandle,
    state: State<'_, SharedState>,
    position_secs: Option<f64>,
    duration_secs: Option<f64>,
    _ended: Option<bool>,
) -> Result<PlaybackState, String> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    if let Some(pos) = position_secs {
        state.mobile_player.sync_external_position(pos);
    }

    let mut updated_track: Option<Track> = None;
    let mut should_emit = false;
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        if let Some(pos) = position_secs {
            if pos.is_finite() && pos >= 0.0 {
                pb.position_secs = pos;
            }
        }
        if let Some(dur) = duration_secs {
            if dur.is_finite()
                && dur > 0.0
                && (pb.duration_secs <= 0.0 || (pb.duration_secs - dur).abs() > 1.0)
            {
                pb.duration_secs = dur;
                should_emit = true;
                if let Some(ref mut cur) = pb.current_track {
                    if cur.duration_secs == 0 {
                        cur.duration_secs = dur.round() as u64;
                        updated_track = Some(cur.clone());
                    }
                }
            }
        }
        pb.clone()
    };

    if !state.is_incognito() {
        if let Some(track) = updated_track {
            let _ = state.db.upsert_track(&track);
        }
    }
    if should_emit {
        emit_playback(&app, state.inner());
    }
    Ok(snap)
}

#[tauri::command]
async fn toggle_like(state: State<'_, SharedState>, track: Track) -> Result<bool, String> {
    if state.db.is_liked(&track.id).map_err(map_err)? {
        state.db.unlike_track(&track.id).map_err(map_err)?;
        Ok(false)
    } else {
        state.db.like_track(&track).map_err(map_err)?;
        Ok(true)
    }
}

#[tauri::command]
async fn list_liked_tracks(state: State<'_, SharedState>) -> Result<Vec<Track>, String> {
    state.db.list_liked_tracks().map_err(map_err)
}

#[tauri::command]
async fn list_history(
    state: State<'_, SharedState>,
    limit: Option<usize>,
) -> Result<Vec<Track>, String> {
    state.db.list_history(limit.unwrap_or(40)).map_err(map_err)
}

#[tauri::command]
async fn list_playlists(state: State<'_, SharedState>) -> Result<Vec<Playlist>, String> {
    state.db.list_playlists().map_err(map_err)
}

#[tauri::command]
async fn create_playlist(
    state: State<'_, SharedState>,
    name: String,
    description: Option<String>,
) -> Result<Playlist, String> {
    state
        .db
        .create_playlist(&name, description.as_deref())
        .map_err(map_err)
}

#[tauri::command]
async fn delete_playlist(state: State<'_, SharedState>, playlist_id: String) -> Result<(), String> {
    state.db.delete_playlist(&playlist_id).map_err(map_err)
}

#[tauri::command]
async fn get_playlist_detail(
    state: State<'_, SharedState>,
    playlist_id: String,
) -> Result<PlaylistDetail, String> {
    state.db.get_playlist_detail(&playlist_id).map_err(map_err)
}

#[tauri::command]
async fn add_track_to_playlist(
    state: State<'_, SharedState>,
    playlist_id: String,
    track: Track,
) -> Result<(), String> {
    state
        .db
        .add_track_to_playlist(&playlist_id, &track)
        .map_err(map_err)
}

#[tauri::command]
async fn remove_track_from_playlist(
    state: State<'_, SharedState>,
    playlist_id: String,
    position: usize,
) -> Result<(), String> {
    state
        .db
        .remove_track_from_playlist(&playlist_id, position)
        .map_err(map_err)
}

#[tauri::command]
async fn export_library_json(state: State<'_, SharedState>) -> Result<String, String> {
    let export = state.db.export_library().map_err(map_err)?;
    serde_json::to_string_pretty(&export).map_err(map_err)
}

#[tauri::command]
async fn import_library_json(state: State<'_, SharedState>, json: String) -> Result<usize, String> {
    let parsed: LibraryExport = serde_json::from_str(&json).map_err(map_err)?;
    state.db.import_library(&parsed).map_err(map_err)
}

#[tauri::command]
async fn set_incognito_mode(
    app: AppHandle,
    state: State<'_, SharedState>,
    enabled: bool,
) -> Result<PlaybackState, String> {
    state.incognito.store(enabled, Ordering::Relaxed);
    state.proxy.set_incognito(enabled).await;
    let snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.incognito = enabled;
        pb.clone()
    };
    emit_playback(&app, state.inner());
    Ok(snap)
}

#[tauri::command]
async fn fetch_lyrics(state: State<'_, SharedState>, track: Track) -> Result<LyricsResult, String> {
    let persist = !state.is_incognito();
    state
        .lyrics
        .fetch_for_track_with_options(Some(&state.db), &track, persist)
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn get_settings(state: State<'_, SharedState>) -> Result<AppSettings, String> {
    state.db.load_settings().map_err(map_err)
}

#[tauri::command]
async fn update_settings(
    state: State<'_, SharedState>,
    settings: AppSettings,
    nvidia_api_key: Option<String>,
) -> Result<AppSettings, String> {
    state.db.save_settings(&settings).map_err(map_err)?;
    state.proxy.set_max_cache_mb(settings.cache_max_mb).await;
    if let Some(key) = nvidia_api_key {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            state
                .db
                .set_nvidia_api_key(Some(trimmed))
                .map_err(map_err)?;
        }
    }
    state.db.load_settings().map_err(map_err)
}

#[tauri::command]
async fn clear_nvidia_api_key(state: State<'_, SharedState>) -> Result<AppSettings, String> {
    state.db.set_nvidia_api_key(None).map_err(map_err)?;
    state.db.load_settings().map_err(map_err)
}

#[tauri::command]
async fn get_transparency_snapshot(
    state: State<'_, SharedState>,
) -> Result<TransparencySnapshot, String> {
    let settings = state.db.load_settings().map_err(map_err)?;
    let active_stream = state
        .playback
        .lock()
        .expect("playback mutex poisoned")
        .stream_info
        .clone();
    let (cache_bytes, cached_tracks) = state.cache.stats();
    Ok(TransparencySnapshot {
        active_stream,
        cache_bytes,
        cached_tracks,
        sponsor_segments_skipped: state.sponsor_skipped.load(Ordering::Relaxed),
        ai_enabled: settings.ai_enabled,
        ai_logs: state.ai.logs(),
        network_policy: "Direct device-to-YouTube Innertube, LRCLIB, SponsorBlock, and optional user-toggled NVIDIA NIM only. Zero telemetry or ad servers."
            .to_string(),
    })
}

#[tauri::command]
async fn clear_audio_cache(state: State<'_, SharedState>) -> Result<(), String> {
    state.cache.clear().map_err(map_err)
}

#[tauri::command]
async fn clear_listening_history(state: State<'_, SharedState>) -> Result<(), String> {
    state.db.clear_history().map_err(map_err)
}

#[tauri::command]
async fn clear_library_data(state: State<'_, SharedState>) -> Result<(), String> {
    state.db.clear_library().map_err(map_err)
}

#[tauri::command]
async fn factory_reset_app(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(AppSettings, PlaybackState), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    state.player.stop();
    #[cfg(any(target_os = "android", target_os = "ios"))]
    state.mobile_player.stop();

    {
        let mut q = state.queue.lock().expect("queue mutex poisoned");
        q.set_queue(Vec::new(), 0);
    }
    state.incognito.store(false, Ordering::Relaxed);
    state.proxy.set_incognito(false).await;
    let pb_snap = {
        let mut pb = state.playback.lock().expect("playback mutex poisoned");
        pb.status = PlaybackStatus::Stopped;
        pb.current_track = None;
        pb.position_secs = 0.0;
        pb.duration_secs = 0.0;
        pb.incognito = false;
        pb.queue.clear();
        pb.queue_index = None;
        pb.stream_info = None;
        pb.error = None;
        pb.clone()
    };
    emit_playback(&app, state.inner());

    state.sponsor_skipped.store(0, Ordering::Relaxed);
    state.cache.clear().map_err(map_err)?;
    state.db.reset_all_data().map_err(map_err)?;
    let defaults = state.db.load_settings().map_err(map_err)?;
    state.proxy.set_max_cache_mb(defaults.cache_max_mb).await;
    Ok((defaults, pb_snap))
}

#[tauri::command]
async fn ai_test_connection(state: State<'_, SharedState>) -> Result<String, String> {
    let settings = state.db.load_settings().map_err(map_err)?;
    let key = state.db.get_nvidia_api_key().map_err(map_err)?;
    state
        .ai
        .test_connection(&settings, key.as_deref())
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn ai_generate_playlist(
    state: State<'_, SharedState>,
    prompt: String,
) -> Result<AiPlaylistResponse, String> {
    let settings = state.db.load_settings().map_err(map_err)?;
    let key = state.db.get_nvidia_api_key().map_err(map_err)?;
    let suggestion = state
        .ai
        .generate_playlist_ideas(&settings, key.as_deref(), &prompt)
        .await
        .map_err(map_err)?;

    let mut tracks = Vec::new();
    for query in suggestion.search_queries.iter().take(10) {
        if let Ok(found) = state.yt.search_tracks(query).await {
            if let Some(first) = found.into_iter().next() {
                tracks.push(first);
            }
        }
    }
    Ok(AiPlaylistResponse { suggestion, tracks })
}

#[tauri::command]
async fn ai_suggest_next(
    state: State<'_, SharedState>,
    count: Option<usize>,
) -> Result<Vec<Track>, String> {
    let settings = state.db.load_settings().map_err(map_err)?;
    let key = state.db.get_nvidia_api_key().map_err(map_err)?;
    let mut seed = state
        .queue
        .lock()
        .expect("queue mutex poisoned")
        .tracks()
        .to_vec();
    if seed.is_empty() {
        seed = state.db.list_history(8).map_err(map_err)?;
    }
    let queries = state
        .ai
        .suggest_next_queries(&settings, key.as_deref(), &seed, count.unwrap_or(5))
        .await
        .map_err(map_err)?;

    let mut out = Vec::new();
    for q in queries {
        if let Ok(found) = state.yt.search_tracks(&q).await {
            if let Some(first) = found.into_iter().next() {
                out.push(first);
            }
        }
    }
    Ok(out)
}

#[tauri::command]
async fn ai_analyze_lyrics(
    state: State<'_, SharedState>,
    track: Track,
    lyrics: String,
    target_language: Option<String>,
) -> Result<String, String> {
    let settings = state.db.load_settings().map_err(map_err)?;
    let key = state.db.get_nvidia_api_key().map_err(map_err)?;
    state
        .ai
        .analyze_or_translate_lyrics(
            &settings,
            key.as_deref(),
            &track,
            &lyrics,
            target_language.as_deref(),
        )
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
async fn check_for_update() -> Result<updater::UpdateInfo, String> {
    updater::check_github_release().await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "tunify_app_lib=info,tunify_audio=info,tunify_yt=info".into()),
        )
        .try_init();

    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());

    #[cfg(any(target_os = "android", target_os = "ios"))]
    let builder = builder.plugin(tauri_plugin_native_audio::init());

    builder
        .on_window_event(|window, event| {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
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

            let db = Database::open(data_dir.join("tunify.sqlite3"))?;
            let initial_cache_mb = db
                .load_settings()
                .map(|s| s.cache_max_mb)
                .unwrap_or(1024);
            let yt = YouTubeClient::new(Some(&cache_dir.join("rustypipe")))?;
            let lyrics = LyricsClient::new();
            let ai = NvidiaNimClient::new();
            let cache = AudioCache::new(cache_dir.join("audio"))?;
            let proxy = tauri::async_runtime::block_on(LocalProxyServer::start(cache.clone()))?;
            tauri::async_runtime::block_on(proxy.set_max_cache_mb(initial_cache_mb));

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let (engine_tx, mut engine_rx) = tokio::sync::mpsc::unbounded_channel::<EngineEvent>();
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let player = DesktopPlayer::spawn(move |ev| {
                let _ = engine_tx.send(ev);
            });

            #[cfg(any(target_os = "android", target_os = "ios"))]
            let mobile_handle = app_handle.clone();
            #[cfg(any(target_os = "android", target_os = "ios"))]
            let mobile_player = MobilePlayer::new(move |directive| {
                let payload = match directive {
                    MobilePlayerDirective::LoadUrl { url, volume } => {
                        serde_json::json!({ "action": "load", "url": url, "volume": volume })
                    }
                    MobilePlayerDirective::Play => serde_json::json!({ "action": "play" }),
                    MobilePlayerDirective::Pause => serde_json::json!({ "action": "pause" }),
                    MobilePlayerDirective::Stop => serde_json::json!({ "action": "stop" }),
                    MobilePlayerDirective::Seek(secs) => {
                        serde_json::json!({ "action": "seek", "position_secs": secs })
                    }
                    MobilePlayerDirective::SetVolume(v) => {
                        serde_json::json!({ "action": "volume", "volume": v })
                    }
                };
                let _ = mobile_handle.emit("tunify://mobile-audio", payload);
            });

            let state = Arc::new(TunifyAppState {
                db,
                yt,
                lyrics,
                ai,
                cache,
                proxy,
                queue: Mutex::new(QueueManager::new()),
                playback: Mutex::new(PlaybackState::default()),
                incognito: AtomicBool::new(false),
                sponsor_skipped: AtomicU64::new(0),
                bg_req_seq: AtomicU64::new(0),
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                player,
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                media_keys: Mutex::new(None),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                mobile_player,
            });

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let mk_app = app_handle.clone();
                let mk_state = state.clone();
                let bridge = bind_window_media_keys(&app_handle, move |event| {
                    let app = mk_app.clone();
                    let st = mk_state.clone();
                    tauri::async_runtime::spawn(async move {
                        match event {
                            MediaControlEvent::Play => {
                                st.player.play();
                                {
                                    let mut pb = st.playback.lock().expect("pb mutex");
                                    pb.status = PlaybackStatus::Playing;
                                }
                                emit_playback(&app, &st);
                            }
                            MediaControlEvent::Pause => {
                                st.player.pause();
                                {
                                    let mut pb = st.playback.lock().expect("pb mutex");
                                    pb.status = PlaybackStatus::Paused;
                                }
                                emit_playback(&app, &st);
                            }
                            MediaControlEvent::Toggle => {
                                let is_playing = st.playback.lock().expect("pb mutex").status
                                    == PlaybackStatus::Playing;
                                if is_playing {
                                    st.player.pause();
                                    st.playback.lock().expect("pb mutex").status =
                                        PlaybackStatus::Paused;
                                } else {
                                    st.player.play();
                                    st.playback.lock().expect("pb mutex").status =
                                        PlaybackStatus::Playing;
                                }
                                emit_playback(&app, &st);
                            }
                            MediaControlEvent::Next => {
                                let _ = advance_queue(&app, &st, true, true).await;
                            }
                            MediaControlEvent::Previous => {
                                let prev = {
                                    let mut q = st.queue.lock().expect("q mutex");
                                    q.previous().cloned()
                                };
                                if let Some(track) = prev {
                                    let _ = play_track_internal(&app, &st, track, true).await;
                                }
                            }
                            _ => {}
                        }
                    });
                });
                *state.media_keys.lock().expect("media_keys mutex") = bridge;
            }

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let ev_app = app_handle.clone();
                let ev_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    while let Some(ev) = engine_rx.recv().await {
                        match ev {
                            EngineEvent::TrackEnded => {
                                let _ = advance_queue(&ev_app, &ev_state, false, true).await;
                            }
                            EngineEvent::Error(msg) => {
                                {
                                    let mut pb = ev_state.playback.lock().expect("pb mutex");
                                    pb.status = PlaybackStatus::Error;
                                    pb.error = Some(msg);
                                }
                                emit_playback(&ev_app, &ev_state);
                            }
                        }
                    }
                });
            }

            // Periodic playback position emitter + SponsorBlock segment skipper
            {
                let tick_app = app_handle.clone();
                let tick_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_millis(350));
                    loop {
                        interval.tick().await;
                        let is_playing = tick_state
                            .playback
                            .lock()
                            .expect("pb mutex")
                            .status
                            == PlaybackStatus::Playing;
                        if !is_playing {
                            continue;
                        }

                        #[cfg(not(any(target_os = "android", target_os = "ios")))]
                        let pos = tick_state.player.position_secs();
                        #[cfg(any(target_os = "android", target_os = "ios"))]
                        let pos = tick_state.mobile_player.position_secs();

                        let skip_target = {
                            let mut pb = tick_state.playback.lock().expect("pb mutex");
                            pb.position_secs = pos;
                            pb.stream_info.as_ref().and_then(|s| {
                                s.sponsorblock_segments
                                    .iter()
                                    .find(|seg| pos >= seg.start_secs && pos < seg.end_secs - 0.4)
                                    .map(|seg| seg.end_secs)
                            })
                        };

                        if let Some(target_secs) = skip_target {
                            #[cfg(not(any(target_os = "android", target_os = "ios")))]
                            tick_state.player.seek(target_secs);
                            #[cfg(any(target_os = "android", target_os = "ios"))]
                            tick_state.mobile_player.seek(target_secs);
                            tick_state.sponsor_skipped.fetch_add(1, Ordering::Relaxed);
                            tick_state.playback.lock().expect("pb mutex").position_secs =
                                target_secs;
                        }
                        emit_playback(&tick_app, &tick_state);
                    }
                });
            }

            // Lightweight ~30fps audio meter emitter for reactive vinyl visuals
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let meter_app = app_handle.clone();
                let meter_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_millis(33));
                    let mut was_active = false;
                    loop {
                        interval.tick().await;
                        let is_playing = meter_state.player.is_playing();
                        if is_playing {
                            let lvl = meter_state.player.audio_level();
                            let _ = meter_app.emit(
                                AUDIO_LEVEL_EVENT,
                                AudioLevelPayload {
                                    level: lvl.level,
                                    bass: lvl.bass,
                                    peak: lvl.peak,
                                },
                            );
                            was_active = true;
                        } else if was_active {
                            let _ = meter_app.emit(
                                AUDIO_LEVEL_EVENT,
                                AudioLevelPayload {
                                    level: 0.0,
                                    bass: 0.0,
                                    peak: 0.0,
                                },
                            );
                            was_active = false;
                        }
                    }
                });
            }

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.set_icon(tauri::include_image!("./icons/128x128.png"));
            }

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let bg_js = include_str!("bg_worker.js")
                    .replace("__TUNIFY_PROXY_BASE__", &state.proxy.base_url());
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

            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            search_music,
            get_search_suggestions,
            get_proxy_base_url,
            mint_po_token,
            get_home_recommendations,
            get_track_radio,
            import_youtube_playlist,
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
