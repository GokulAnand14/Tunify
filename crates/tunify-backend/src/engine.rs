use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tunify_ai::NvidiaNimClient;
use tunify_audio::{AudioCache, LocalProxyServer, StreamTarget};
use tunify_core::{
    AiPlaylistSuggestion, AppSettings, AudioQuality, Database, LibraryExport, LyricsResult,
    PlaybackDispatch, PlaybackState, PlaybackStatus, Playlist, PlaylistDetail, QueueManager,
    SearchSuggestions, SpotifyImportResult, StreamInfo, Track, TransparencySnapshot,
};
use tunify_lyrics::LyricsClient;
use tunify_yt::YouTubeClient;

use crate::updater::{self, UpdateInfo};

pub const PLAYBACK_EVENT: &str = "tunify://playback-state";
pub const SABR_REQUIRED_EVENT: &str = "tunify://sabr-required";
pub const AUDIO_LEVEL_EVENT: &str = "tunify://audio-level";

#[derive(Debug, Clone, Serialize)]
pub struct AudioLevelPayload {
    pub level: f32,
    pub bass: f32,
    pub peak: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SabrRequiredPayload {
    pub track: Track,
    pub proxy_base_url: String,
    pub quality: AudioQuality,
}

#[derive(Debug, Serialize)]
pub struct AiPlaylistResponse {
    pub suggestion: AiPlaylistSuggestion,
    pub tracks: Vec<Track>,
}

pub enum PlaybackAudioSource {
    CachedFile(PathBuf),
    EphemeralBytes(Vec<u8>),
}

pub trait BackendSink: Send + Sync + 'static {
    fn emit_playback(&self, state: &PlaybackState);
    fn emit_sabr_required(&self, payload: &SabrRequiredPayload);
    fn emit_audio_level(&self, payload: &AudioLevelPayload);
}

#[derive(Default)]
pub struct NoopSink;

impl BackendSink for NoopSink {
    fn emit_playback(&self, _state: &PlaybackState) {}
    fn emit_sabr_required(&self, _payload: &SabrRequiredPayload) {}
    fn emit_audio_level(&self, _payload: &AudioLevelPayload) {}
}

pub trait AudioBackend: Send + Sync + 'static {
    fn load_cached(
        &self,
        path: PathBuf,
        proxy_url: String,
        volume: f32,
        loudness_db: Option<f32>,
    ) -> Result<Option<f64>, String>;

    fn load_ephemeral(
        &self,
        bytes: Vec<u8>,
        proxy_url: String,
        volume: f32,
        loudness_db: Option<f32>,
    ) -> Result<Option<f64>, String>;

    fn load_stream(&self, proxy_url: String, volume: f32) -> Result<Option<f64>, String>;

    fn play(&self);
    fn pause(&self);
    fn stop(&self);
    fn seek(&self, position_secs: f64);
    fn set_volume(&self, volume: f32);
    fn position_secs(&self) -> f64;

    fn sync_external_position(&self, _secs: f64) {}

    fn prefers_direct_streams(&self) -> bool {
        false
    }

    fn takes_ephemeral_bytes(&self) -> bool {
        true
    }

    fn mint_po_token<'a>(
        &'a self,
        _video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async { Err("WebPO minting helper is not yet implemented on mobile".to_string()) })
    }

    fn extract_watch_sabr<'a>(
        &'a self,
        _video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async { Err("Watch SABR extraction not supported on this platform".to_string()) })
    }

    fn sabr_fetch<'a>(
        &'a self,
        _payload_json: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async { Err("SABR WebView fetch not supported on this platform".to_string()) })
    }
}

pub struct TunifyEngine {
    pub db: Database,
    pub yt: YouTubeClient,
    pub lyrics: LyricsClient,
    pub ai: NvidiaNimClient,
    pub cache: AudioCache,
    pub proxy: LocalProxyServer,
    pub queue: Mutex<QueueManager>,
    pub playback: Mutex<PlaybackState>,
    pub incognito: AtomicBool,
    pub sponsor_skipped: AtomicU64,
    pub sabr_fallback_id: Mutex<Option<String>>,
    pub pending_resume_seek: Mutex<Option<(String, f64)>>,
    pub app_version: String,
    pub audio: Arc<dyn AudioBackend>,
    pub sink: Arc<dyn BackendSink>,
}

fn map_err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn infer_codec_from_ext(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "webm" | "ogg" => "opus",
        "mp3" => "mp3",
        "flac" => "flac",
        _ => "mp4a.40.2 (AAC)",
    }
}

impl TunifyEngine {
    pub async fn initialize(
        data_dir: &Path,
        cache_dir: &Path,
        app_version: String,
        audio: Arc<dyn AudioBackend>,
        sink: Arc<dyn BackendSink>,
    ) -> Result<Arc<Self>, String> {
        let db = Database::open(data_dir.join("tunify.sqlite3")).map_err(map_err)?;
        let initial_cache_mb = db.load_settings().map(|s| s.cache_max_mb).unwrap_or(1024);
        let yt = YouTubeClient::new(Some(&cache_dir.join("rustypipe"))).map_err(map_err)?;
        let lyrics = LyricsClient::new();
        let ai = NvidiaNimClient::new();
        let cache = AudioCache::new(cache_dir.join("audio")).map_err(map_err)?;
        let proxy = LocalProxyServer::start(cache.clone())
            .await
            .map_err(map_err)?;
        proxy.set_max_cache_mb(initial_cache_mb).await;

        let engine = Arc::new(Self {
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
            sabr_fallback_id: Mutex::new(None),
            pending_resume_seek: Mutex::new(None),
            app_version,
            audio,
            sink,
        });

        engine.restore_session_from_db();
        engine.spawn_position_ticker();
        Ok(engine)
    }

    fn restore_session_from_db(&self) {
        let Ok(Some(sess)) = self.db.load_playback_session() else {
            return;
        };
        if sess.queue.is_empty() {
            return;
        }
        let (tracks, queue_index, current_track, repeat, shuffle) = {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.restore(sess.queue, sess.queue_index, sess.shuffle, sess.repeat);
            (
                q.tracks().to_vec(),
                q.current_index(),
                q.current_track().cloned(),
                q.repeat(),
                q.shuffle(),
            )
        };
        let duration_secs = current_track
            .as_ref()
            .map(|t| t.duration_secs as f64)
            .unwrap_or(0.0);
        let position_secs = if duration_secs > 0.0 {
            sess.position_secs.clamp(0.0, duration_secs)
        } else {
            sess.position_secs.max(0.0)
        };
        let volume = sess.volume.clamp(0.0, 1.0);
        self.audio.set_volume(volume);

        let mut pb = self.playback.lock().expect("playback mutex poisoned");
        pb.status = if current_track.is_some() {
            PlaybackStatus::Paused
        } else {
            PlaybackStatus::Stopped
        };
        pb.current_track = current_track;
        pb.stream_info = None;
        pb.position_secs = position_secs;
        pb.duration_secs = duration_secs;
        pb.volume = volume;
        pb.repeat = repeat;
        pb.shuffle = shuffle;
        pb.queue = tracks;
        pb.queue_index = queue_index;
        pb.error = None;
    }

    fn persist_session(&self) {
        if self.is_incognito() {
            return;
        }
        let session = {
            let pb = self.playback.lock().expect("playback mutex poisoned");
            if pb.queue.is_empty() {
                None
            } else {
                Some(tunify_core::PersistedPlaybackSession {
                    queue: pb.queue.clone(),
                    queue_index: pb.queue_index,
                    position_secs: pb.position_secs,
                    repeat: pb.repeat,
                    shuffle: pb.shuffle,
                    volume: pb.volume,
                })
            }
        };
        let _ = self.db.save_playback_session(session.as_ref());
    }

    pub fn is_incognito(&self) -> bool {
        self.incognito.load(Ordering::Relaxed)
    }

    pub fn emit_playback(&self) {
        let snap = self
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .clone();
        self.sink.emit_playback(&snap);
    }

    fn spawn_position_ticker(self: &Arc<Self>) {
        let engine = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(350));
            let mut tick_count: u64 = 0;
            loop {
                interval.tick().await;
                let is_playing = engine
                    .playback
                    .lock()
                    .expect("playback mutex poisoned")
                    .status
                    == PlaybackStatus::Playing;
                if !is_playing {
                    continue;
                }

                tick_count = tick_count.wrapping_add(1);
                let pos = engine.audio.position_secs();
                let skip_target = {
                    let mut pb = engine.playback.lock().expect("playback mutex poisoned");
                    pb.position_secs = pos;
                    pb.stream_info.as_ref().and_then(|s| {
                        s.sponsorblock_segments
                            .iter()
                            .find(|seg| pos >= seg.start_secs && pos < seg.end_secs - 0.4)
                            .map(|seg| seg.end_secs)
                    })
                };

                if let Some(target_secs) = skip_target {
                    engine.audio.seek(target_secs);
                    engine.sponsor_skipped.fetch_add(1, Ordering::Relaxed);
                    engine
                        .playback
                        .lock()
                        .expect("playback mutex poisoned")
                        .position_secs = target_secs;
                }
                if tick_count % 28 == 0 {
                    engine.persist_session();
                }
                engine.emit_playback();
            }
        });
    }

    fn spawn_sponsorblock_lookup(self: &Arc<Self>, video_id: String) {
        let engine = Arc::clone(self);
        tokio::spawn(async move {
            let segments = engine.yt.fetch_sponsorblock_segments(&video_id).await;
            if segments.is_empty() {
                return;
            }
            let updated = {
                let mut pb = engine.playback.lock().expect("playback mutex poisoned");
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
                engine.emit_playback();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize_started_playback(
        self: &Arc<Self>,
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

        if !self.is_incognito() {
            let _ = self.db.record_play(&effective_track);
        }

        let (mut queue_snapshot, queue_index) = {
            let q = self.queue.lock().expect("queue mutex poisoned");
            (q.tracks().to_vec(), q.current_index())
        };
        if let Some(idx) = queue_index {
            if let Some(item) = queue_snapshot.get_mut(idx) {
                if item.duration_secs == 0 && effective_track.duration_secs > 0 {
                    item.duration_secs = effective_track.duration_secs;
                }
            }
        }

        let resume_secs = {
            let mut guard = self
                .pending_resume_seek
                .lock()
                .expect("pending resume seek mutex");
            if guard.as_ref().map(|(id, _)| id.as_str()) == Some(track.id.as_str()) {
                guard.take().map(|(_, s)| s)
            } else {
                None
            }
        }
        .filter(|&s| s > 1.0 && (effective_duration <= 0.0 || s < effective_duration - 2.0));

        if let Some(secs) = resume_secs {
            self.audio.seek(secs);
        }

        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.status = PlaybackStatus::Playing;
            pb.current_track = Some(effective_track);
            pb.stream_info = Some(stream_info);
            pb.position_secs = resume_secs.unwrap_or(0.0);
            pb.duration_secs = effective_duration;
            pb.queue = queue_snapshot;
            pb.queue_index = queue_index;
            pb.error = None;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();

        if sponsorblock_enabled {
            self.spawn_sponsorblock_lookup(track.id.clone());
        }

        snap
    }

    #[allow(clippy::too_many_arguments)]
    fn start_resolved_playback(
        self: &Arc<Self>,
        track: &Track,
        audio_source: PlaybackAudioSource,
        codec: String,
        bitrate_kbps: u32,
        source_host: String,
        loudness_db: Option<f32>,
        sponsorblock_enabled: bool,
    ) -> Result<PlaybackState, String> {
        let proxy_url = format!("{}/stream/{}", self.proxy.base_url(), track.id);
        let (cached, cache_path) = match &audio_source {
            PlaybackAudioSource::CachedFile(path) => {
                (true, Some(path.to_string_lossy().to_string()))
            }
            PlaybackAudioSource::EphemeralBytes(_) => (false, None),
        };

        let volume = self
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .volume;

        let decoded_secs = match audio_source {
            PlaybackAudioSource::CachedFile(path) => {
                self.audio
                    .load_cached(path, proxy_url.clone(), volume, loudness_db)
            }
            PlaybackAudioSource::EphemeralBytes(bytes) => {
                self.audio
                    .load_ephemeral(bytes, proxy_url.clone(), volume, loudness_db)
            }
        }
        .map_err(|e| {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.status = PlaybackStatus::Error;
            pb.error = Some(e.clone());
            e
        })?;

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

        Ok(self.finalize_started_playback(track, decoded_secs, stream_info, sponsorblock_enabled))
    }

    async fn play_track_internal(
        self: &Arc<Self>,
        track: Track,
        emit_sabr_event: bool,
    ) -> Result<PlaybackDispatch, String> {
        *self.sabr_fallback_id.lock().expect("sabr fallback mutex") = None;
        let settings = self.db.load_settings().map_err(map_err)?;
        let (queue_snapshot, queue_index) = {
            let q = self.queue.lock().expect("queue mutex poisoned");
            (q.tracks().to_vec(), q.current_index())
        };

        self.proxy.clear_ephemeral().await;

        if let Some(cached_path) = self.cache.find_cached(&track.id) {
            let codec = infer_codec_from_ext(&cached_path).to_string();
            let snap = match self.start_resolved_playback(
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
                    self.emit_playback();
                    return Err(err);
                }
            };
            return Ok(PlaybackDispatch {
                state: snap,
                needs_sabr: false,
                proxy_base_url: self.proxy.base_url(),
                quality: settings.preferred_audio_quality,
            });
        }

        self.audio.stop();

        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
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
        self.emit_playback();

        if self.audio.prefers_direct_streams() {
            match tokio::time::timeout(
                Duration::from_secs(6),
                self.yt.resolve_audio_stream(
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
                    if self.proxy.probe_stream_url(&resolved.stream_url).await {
                        let still_active = self
                            .playback
                            .lock()
                            .expect("playback mutex poisoned")
                            .current_track
                            .as_ref()
                            .map(|t| t.id.as_str())
                            == Some(track.id.as_str());
                        if !still_active {
                            return Ok(PlaybackDispatch {
                                state: self
                                    .playback
                                    .lock()
                                    .expect("playback mutex poisoned")
                                    .clone(),
                                needs_sabr: false,
                                proxy_base_url: self.proxy.base_url(),
                                quality: settings.preferred_audio_quality,
                            });
                        }

                        let proxy_url = self
                            .proxy
                            .register_target(StreamTarget {
                                video_id: track.id.clone(),
                                upstream_url: resolved.stream_url.clone(),
                                format: resolved.format.clone(),
                            })
                            .await;

                        if !self.is_incognito() {
                            let bg_cache = self.cache.clone();
                            let bg_id = track.id.clone();
                            let bg_fmt = resolved.format.clone();
                            let bg_url = resolved.stream_url.clone();
                            let bg_max_mb = settings.cache_max_mb;
                            tokio::spawn(async move {
                                if let Err(err) = bg_cache
                                    .ensure_cached(&bg_id, &bg_fmt, &bg_url, bg_max_mb)
                                    .await
                                {
                                    tracing::warn!(video_id = %bg_id, error = %err, "background cache failed");
                                }
                            });
                        }

                        let volume = self
                            .playback
                            .lock()
                            .expect("playback mutex poisoned")
                            .volume;
                        let decoded_secs = self.audio.load_stream(proxy_url.clone(), volume)?;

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
                        let started = self.finalize_started_playback(
                            &track,
                            decoded_secs,
                            stream_info,
                            false,
                        );
                        return Ok(PlaybackDispatch {
                            state: started,
                            needs_sabr: false,
                            proxy_base_url: self.proxy.base_url(),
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
        }

        let proxy_base_url = self.proxy.base_url();
        if emit_sabr_event {
            self.sink.emit_sabr_required(&SabrRequiredPayload {
                track,
                proxy_base_url: proxy_base_url.clone(),
                quality: settings.preferred_audio_quality,
            });
        }

        Ok(PlaybackDispatch {
            state: snap,
            needs_sabr: true,
            proxy_base_url,
            quality: settings.preferred_audio_quality,
        })
    }

    pub async fn advance_queue(
        self: &Arc<Self>,
        manual_skip: bool,
        emit_sabr_event: bool,
    ) -> Result<PlaybackDispatch, String> {
        let next = {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.next(manual_skip).cloned()
        };
        let settings = self.db.load_settings().map_err(map_err)?;
        if let Some(track) = next {
            self.play_track_internal(track, emit_sabr_event).await
        } else {
            self.audio.stop();
            let snap = {
                let mut pb = self.playback.lock().expect("playback mutex poisoned");
                pb.status = PlaybackStatus::Stopped;
                pb.position_secs = 0.0;
                pb.queue_index = None;
                pb.clone()
            };
            self.emit_playback();
            Ok(PlaybackDispatch {
                state: snap,
                needs_sabr: false,
                proxy_base_url: self.proxy.base_url(),
                quality: settings.preferred_audio_quality,
            })
        }
    }

    pub async fn handle_track_ended(self: &Arc<Self>) {
        let _ = self.advance_queue(false, true).await;
    }

    pub async fn handle_media_action(self: &Arc<Self>, action: &str) {
        match action {
            "play" => {
                let needs_load = {
                    let pb = self.playback.lock().expect("pb mutex");
                    pb.status == PlaybackStatus::Paused && pb.stream_info.is_none()
                };
                if needs_load {
                    let _ = self.toggle_play_pause().await;
                } else {
                    self.audio.play();
                    self.playback.lock().expect("pb mutex").status = PlaybackStatus::Playing;
                    self.emit_playback();
                }
            }
            "pause" => {
                self.audio.pause();
                self.playback.lock().expect("pb mutex").status = PlaybackStatus::Paused;
                self.persist_session();
                self.emit_playback();
            }
            "toggle" => {
                let _ = self.toggle_play_pause().await;
            }
            "next" => {
                let _ = self.advance_queue(true, true).await;
            }
            "previous" => {
                let prev = {
                    let mut q = self.queue.lock().expect("q mutex");
                    q.previous().cloned()
                };
                if let Some(track) = prev {
                    let _ = self.play_track_internal(track, true).await;
                }
            }
            "ended" => {
                let _ = self.advance_queue(false, true).await;
            }
            _ => {}
        }
    }

    pub fn set_playback_error(&self, message: String) {
        let fallback_track = {
            let mut pb = self.playback.lock().expect("pb mutex");
            let can_fallback = pb
                .stream_info
                .as_ref()
                .map(|si| !si.cached && si.proxy_url.contains("/stream/"))
                .unwrap_or(false);
            if can_fallback && let Some(track) = pb.current_track.clone() {
                let mut tried = self.sabr_fallback_id.lock().expect("sabr fallback mutex");
                if tried.as_deref() != Some(track.id.as_str()) {
                    *tried = Some(track.id.clone());
                    pb.status = PlaybackStatus::Loading;
                    pb.stream_info = None;
                    pb.position_secs = 0.0;
                    pb.error = None;
                    Some(track)
                } else {
                    pb.status = PlaybackStatus::Error;
                    pb.error = Some(message);
                    None
                }
            } else {
                pb.status = PlaybackStatus::Error;
                pb.error = Some(message);
                None
            }
        };
        self.emit_playback();
        if let Some(track) = fallback_track {
            let quality = self
                .db
                .load_settings()
                .map(|s| s.preferred_audio_quality)
                .unwrap_or_default();
            tracing::warn!(video_id = %track.id, "direct stream failed, falling back to SABR");
            self.sink.emit_sabr_required(&SabrRequiredPayload {
                track,
                proxy_base_url: self.proxy.base_url(),
                quality,
            });
        }
    }

    pub async fn search_music(&self, query: String) -> Result<Vec<Track>, String> {
        self.yt.search_tracks(&query).await.map_err(map_err)
    }

    pub async fn get_search_suggestions(&self, query: String) -> Result<SearchSuggestions, String> {
        self.yt.search_suggestions(&query).await.map_err(map_err)
    }

    pub fn get_proxy_base_url(&self) -> String {
        self.proxy.base_url()
    }

    pub async fn mint_po_token(&self, video_id: String) -> Result<String, String> {
        self.audio.mint_po_token(&video_id).await
    }

    pub async fn extract_watch_sabr(&self, video_id: String) -> Result<String, String> {
        self.audio.extract_watch_sabr(&video_id).await
    }

    pub async fn sabr_fetch(&self, payload_json: String) -> Result<String, String> {
        self.audio.sabr_fetch(&payload_json).await
    }

    pub async fn get_home_recommendations(&self) -> Result<Vec<Track>, String> {
        self.yt.home_charts().await.map_err(map_err)
    }

    pub async fn get_track_radio(&self, video_id: String) -> Result<Vec<Track>, String> {
        self.yt.track_radio(&video_id).await.map_err(map_err)
    }

    pub async fn import_youtube_playlist(
        &self,
        url_or_id: String,
        playlist_name: Option<String>,
    ) -> Result<PlaylistDetail, String> {
        let (yt_name, tracks) = self.yt.import_playlist(&url_or_id).await.map_err(map_err)?;
        let final_name = playlist_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(yt_name);
        let created = self
            .db
            .create_playlist(&final_name, Some("Imported from YouTube"))
            .map_err(map_err)?;
        for track in &tracks {
            self.db
                .add_track_to_playlist(&created.id, track)
                .map_err(map_err)?;
        }
        self.db.get_playlist_detail(&created.id).map_err(map_err)
    }

    pub async fn import_spotify_playlist(
        &self,
        url_or_id: String,
        playlist_name: Option<String>,
    ) -> Result<SpotifyImportResult, String> {
        let matched = self
            .yt
            .import_spotify_playlist(&url_or_id)
            .await
            .map_err(map_err)?;
        let final_name = playlist_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(matched.name);
        let created = self
            .db
            .create_playlist(
                &final_name,
                Some("Imported from Spotify (matched via YouTube Music)"),
            )
            .map_err(map_err)?;
        for track in &matched.tracks {
            self.db
                .add_track_to_playlist(&created.id, track)
                .map_err(map_err)?;
        }
        let detail = self.db.get_playlist_detail(&created.id).map_err(map_err)?;
        let matched_count = detail.tracks.len();
        Ok(SpotifyImportResult {
            detail,
            source_total: matched.source_total,
            matched_count,
            skipped_tracks: matched.skipped_tracks,
            truncated_at_limit: matched.truncated_at_limit,
        })
    }

    pub async fn play_track(
        self: &Arc<Self>,
        track: Track,
        queue: Option<Vec<Track>>,
        start_index: Option<usize>,
    ) -> Result<PlaybackDispatch, String> {
        *self
            .pending_resume_seek
            .lock()
            .expect("pending resume seek mutex") = None;
        {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            if let Some(items) = queue {
                let idx = start_index.unwrap_or(0);
                q.set_queue(items, idx);
            } else {
                q.set_queue(vec![track.clone()], 0);
            }
        }
        self.play_track_internal(track, false).await
    }

    pub async fn replace_queue_preserving_current(
        &self,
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
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.set_queue(items, 0);
            (q.tracks().to_vec(), q.current_index())
        };
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.queue = tracks;
            pb.queue_index = idx;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn commit_ingested_track(
        self: &Arc<Self>,
        track: Track,
        codec: String,
        bitrate_kbps: u32,
        source_host: String,
        loudness_db: Option<f32>,
    ) -> Result<PlaybackState, String> {
        let still_active = self
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .current_track
            .as_ref()
            .map(|t| t.id.as_str())
            == Some(track.id.as_str());
        if !still_active {
            return Ok(self
                .playback
                .lock()
                .expect("playback mutex poisoned")
                .clone());
        }

        let audio_source = if self.audio.takes_ephemeral_bytes() {
            if let Some((_ext, bytes)) = self.proxy.take_ephemeral(&track.id).await {
                Some(PlaybackAudioSource::EphemeralBytes(bytes.to_vec()))
            } else {
                self.cache
                    .find_cached(&track.id)
                    .map(PlaybackAudioSource::CachedFile)
            }
        } else if self.proxy.has_ephemeral(&track.id).await {
            Some(PlaybackAudioSource::EphemeralBytes(Vec::new()))
        } else {
            self.cache
                .find_cached(&track.id)
                .map(PlaybackAudioSource::CachedFile)
        };

        let Some(audio_source) = audio_source else {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.status = PlaybackStatus::Error;
            pb.error = Some("Audio download did not reach local cache".to_string());
            let snap = pb.clone();
            drop(pb);
            self.emit_playback();
            return Ok(snap);
        };

        let settings = self.db.load_settings().map_err(map_err)?;
        match self.start_resolved_playback(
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
                self.emit_playback();
                Err(err)
            }
        }
    }

    pub async fn report_playback_error(
        &self,
        track_id: String,
        message: String,
    ) -> Result<PlaybackState, String> {
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            if pb.current_track.as_ref().map(|t| t.id.as_str()) == Some(track_id.as_str()) {
                pb.status = PlaybackStatus::Error;
                pb.error = Some(message);
            }
            pb.clone()
        };
        self.emit_playback();
        Ok(snap)
    }

    pub async fn toggle_play_pause(self: &Arc<Self>) -> Result<PlaybackState, String> {
        let (current_status, needs_load) = {
            let pb = self.playback.lock().expect("playback mutex poisoned");
            (
                pb.status,
                if pb.status == PlaybackStatus::Paused && pb.stream_info.is_none() {
                    pb.current_track
                        .as_ref()
                        .map(|t| (t.clone(), pb.position_secs))
                } else {
                    None
                },
            )
        };

        if let Some((track, resume_pos)) = needs_load {
            *self
                .pending_resume_seek
                .lock()
                .expect("pending resume seek mutex") = Some((track.id.clone(), resume_pos));
            let dispatch = self.play_track_internal(track, true).await?;
            return Ok(dispatch.state);
        }

        let snap = match current_status {
            PlaybackStatus::Playing => {
                self.audio.pause();
                let mut pb = self.playback.lock().expect("playback mutex poisoned");
                pb.status = PlaybackStatus::Paused;
                pb.clone()
            }
            PlaybackStatus::Paused => {
                self.audio.play();
                let mut pb = self.playback.lock().expect("playback mutex poisoned");
                pb.status = PlaybackStatus::Playing;
                pb.clone()
            }
            _ => self
                .playback
                .lock()
                .expect("playback mutex poisoned")
                .clone(),
        };
        if current_status == PlaybackStatus::Playing {
            self.persist_session();
        }
        self.emit_playback();
        Ok(snap)
    }

    pub async fn next_track(self: &Arc<Self>) -> Result<PlaybackDispatch, String> {
        *self
            .pending_resume_seek
            .lock()
            .expect("pending resume seek mutex") = None;
        self.advance_queue(true, false).await
    }

    pub async fn previous_track(self: &Arc<Self>) -> Result<PlaybackDispatch, String> {
        *self
            .pending_resume_seek
            .lock()
            .expect("pending resume seek mutex") = None;
        let prev = {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.previous().cloned()
        };
        if let Some(track) = prev {
            self.play_track_internal(track, false).await
        } else {
            let settings = self.db.load_settings().map_err(map_err)?;
            let snap = self
                .playback
                .lock()
                .expect("playback mutex poisoned")
                .clone();
            Ok(PlaybackDispatch {
                state: snap,
                needs_sabr: false,
                proxy_base_url: self.proxy.base_url(),
                quality: settings.preferred_audio_quality,
            })
        }
    }

    pub async fn seek_to(&self, position_secs: f64) -> Result<PlaybackState, String> {
        let clamped = position_secs.max(0.0);
        let has_stream = self
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .stream_info
            .is_some();
        if has_stream {
            self.audio.seek(clamped);
        }
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.position_secs = clamped;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn set_volume(&self, volume: f32) -> Result<PlaybackState, String> {
        let clamped = volume.clamp(0.0, 1.0);
        self.audio.set_volume(clamped);
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.volume = clamped;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn toggle_shuffle(&self) -> Result<PlaybackState, String> {
        let (shuffle, tracks, idx) = {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            let s = q.toggle_shuffle();
            (s, q.tracks().to_vec(), q.current_index())
        };
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.shuffle = shuffle;
            pb.queue = tracks;
            pb.queue_index = idx;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn cycle_repeat(&self) -> Result<PlaybackState, String> {
        let repeat = self
            .queue
            .lock()
            .expect("queue mutex poisoned")
            .cycle_repeat();
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.repeat = repeat;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn enqueue_track(
        &self,
        track: Track,
        play_next: bool,
    ) -> Result<PlaybackState, String> {
        let (tracks, idx) = {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            if play_next {
                q.enqueue_next(track);
            } else {
                q.enqueue(track);
            }
            (q.tracks().to_vec(), q.current_index())
        };
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.queue = tracks;
            pb.queue_index = idx;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn remove_from_queue(&self, index: usize) -> Result<PlaybackState, String> {
        let (tracks, idx) = {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.remove_at(index);
            (q.tracks().to_vec(), q.current_index())
        };
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.queue = tracks;
            pb.queue_index = idx;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn move_queue_item(
        &self,
        from_index: usize,
        to_index: usize,
    ) -> Result<PlaybackState, String> {
        let (tracks, idx) = {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.move_track(from_index, to_index);
            (q.tracks().to_vec(), q.current_index())
        };
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.queue = tracks;
            pb.queue_index = idx;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub async fn clear_queue(&self) -> Result<PlaybackState, String> {
        *self
            .pending_resume_seek
            .lock()
            .expect("pending resume seek mutex") = None;
        self.audio.stop();
        {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.clear();
        }
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.status = PlaybackStatus::Stopped;
            pb.current_track = None;
            pb.stream_info = None;
            pb.position_secs = 0.0;
            pb.duration_secs = 0.0;
            pb.queue.clear();
            pb.queue_index = None;
            pb.error = None;
            pb.clone()
        };
        self.persist_session();
        self.emit_playback();
        Ok(snap)
    }

    pub fn get_playback_state(&self) -> PlaybackState {
        self.playback
            .lock()
            .expect("playback mutex poisoned")
            .clone()
    }

    pub async fn mobile_sync_audio(
        &self,
        position_secs: Option<f64>,
        duration_secs: Option<f64>,
        _ended: Option<bool>,
    ) -> Result<PlaybackState, String> {
        if let Some(pos) = position_secs {
            if pos.is_finite() && pos >= 0.0 {
                self.audio.sync_external_position(pos);
            }
        }

        let mut updated_track: Option<Track> = None;
        let mut should_emit = false;
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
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

        if !self.is_incognito() {
            if let Some(track) = updated_track {
                let _ = self.db.upsert_track(&track);
            }
        }
        if should_emit {
            self.emit_playback();
        }
        Ok(snap)
    }

    pub async fn toggle_like(&self, track: Track) -> Result<bool, String> {
        if self.db.is_liked(&track.id).map_err(map_err)? {
            self.db.unlike_track(&track.id).map_err(map_err)?;
            Ok(false)
        } else {
            self.db.like_track(&track).map_err(map_err)?;
            Ok(true)
        }
    }

    pub async fn list_liked_tracks(&self) -> Result<Vec<Track>, String> {
        self.db.list_liked_tracks().map_err(map_err)
    }

    pub async fn list_history(&self, limit: Option<usize>) -> Result<Vec<Track>, String> {
        self.db.list_history(limit.unwrap_or(40)).map_err(map_err)
    }

    pub async fn list_playlists(&self) -> Result<Vec<Playlist>, String> {
        self.db.list_playlists().map_err(map_err)
    }

    pub async fn create_playlist(
        &self,
        name: String,
        description: Option<String>,
    ) -> Result<Playlist, String> {
        self.db
            .create_playlist(&name, description.as_deref())
            .map_err(map_err)
    }

    pub async fn delete_playlist(&self, playlist_id: String) -> Result<(), String> {
        self.db.delete_playlist(&playlist_id).map_err(map_err)
    }

    pub async fn get_playlist_detail(&self, playlist_id: String) -> Result<PlaylistDetail, String> {
        self.db.get_playlist_detail(&playlist_id).map_err(map_err)
    }

    pub async fn add_track_to_playlist(
        &self,
        playlist_id: String,
        track: Track,
    ) -> Result<(), String> {
        self.db
            .add_track_to_playlist(&playlist_id, &track)
            .map_err(map_err)
    }

    pub async fn remove_track_from_playlist(
        &self,
        playlist_id: String,
        position: usize,
    ) -> Result<(), String> {
        self.db
            .remove_track_from_playlist(&playlist_id, position)
            .map_err(map_err)
    }

    pub async fn export_library_json(&self) -> Result<String, String> {
        let export = self.db.export_library().map_err(map_err)?;
        serde_json::to_string_pretty(&export).map_err(map_err)
    }

    pub async fn import_library_json(&self, json: String) -> Result<usize, String> {
        let parsed: LibraryExport = serde_json::from_str(&json).map_err(map_err)?;
        self.db.import_library(&parsed).map_err(map_err)
    }

    pub async fn set_incognito_mode(&self, enabled: bool) -> Result<PlaybackState, String> {
        self.incognito.store(enabled, Ordering::Relaxed);
        self.proxy.set_incognito(enabled).await;
        let snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
            pb.incognito = enabled;
            pb.clone()
        };
        self.emit_playback();
        Ok(snap)
    }

    pub async fn fetch_lyrics(&self, track: Track) -> Result<LyricsResult, String> {
        let persist = !self.is_incognito();
        self.lyrics
            .fetch_for_track_with_options(Some(&self.db), &track, persist)
            .await
            .map_err(map_err)
    }

    pub async fn get_settings(&self) -> Result<AppSettings, String> {
        self.db.load_settings().map_err(map_err)
    }

    pub async fn update_settings(
        &self,
        settings: AppSettings,
        nvidia_api_key: Option<String>,
    ) -> Result<AppSettings, String> {
        self.db.save_settings(&settings).map_err(map_err)?;
        self.proxy.set_max_cache_mb(settings.cache_max_mb).await;
        if let Some(key) = nvidia_api_key {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                self.db.set_nvidia_api_key(Some(trimmed)).map_err(map_err)?;
            }
        }
        self.db.load_settings().map_err(map_err)
    }

    pub async fn clear_nvidia_api_key(&self) -> Result<AppSettings, String> {
        self.db.set_nvidia_api_key(None).map_err(map_err)?;
        self.db.load_settings().map_err(map_err)
    }

    pub async fn get_transparency_snapshot(&self) -> Result<TransparencySnapshot, String> {
        let settings = self.db.load_settings().map_err(map_err)?;
        let active_stream = self
            .playback
            .lock()
            .expect("playback mutex poisoned")
            .stream_info
            .clone();
        let (cache_bytes, cached_tracks) = self.cache.stats();
        Ok(TransparencySnapshot {
            active_stream,
            cache_bytes,
            cached_tracks,
            sponsor_segments_skipped: self.sponsor_skipped.load(Ordering::Relaxed),
            ai_enabled: settings.ai_enabled,
            ai_logs: self.ai.logs(),
            network_policy: "Direct device-to-YouTube Innertube, LRCLIB, SponsorBlock, and optional user-toggled NVIDIA NIM only. Zero telemetry or ad servers."
                .to_string(),
        })
    }

    pub async fn clear_audio_cache(&self) -> Result<(), String> {
        self.cache.clear().map_err(map_err)
    }

    pub async fn clear_listening_history(&self) -> Result<(), String> {
        self.db.clear_history().map_err(map_err)
    }

    pub async fn clear_library_data(&self) -> Result<(), String> {
        self.db.clear_library().map_err(map_err)
    }

    pub async fn factory_reset_app(&self) -> Result<(AppSettings, PlaybackState), String> {
        *self
            .pending_resume_seek
            .lock()
            .expect("pending resume seek mutex") = None;
        self.audio.stop();
        {
            let mut q = self.queue.lock().expect("queue mutex poisoned");
            q.set_queue(Vec::new(), 0);
        }
        self.incognito.store(false, Ordering::Relaxed);
        self.proxy.set_incognito(false).await;
        let pb_snap = {
            let mut pb = self.playback.lock().expect("playback mutex poisoned");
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
        self.emit_playback();

        self.sponsor_skipped.store(0, Ordering::Relaxed);
        self.cache.clear().map_err(map_err)?;
        self.db.reset_all_data().map_err(map_err)?;
        let defaults = self.db.load_settings().map_err(map_err)?;
        self.proxy.set_max_cache_mb(defaults.cache_max_mb).await;
        Ok((defaults, pb_snap))
    }

    pub async fn ai_test_connection(&self) -> Result<String, String> {
        let settings = self.db.load_settings().map_err(map_err)?;
        let key = self.db.get_nvidia_api_key().map_err(map_err)?;
        self.ai
            .test_connection(&settings, key.as_deref())
            .await
            .map_err(map_err)
    }

    pub async fn ai_generate_playlist(&self, prompt: String) -> Result<AiPlaylistResponse, String> {
        let settings = self.db.load_settings().map_err(map_err)?;
        let key = self.db.get_nvidia_api_key().map_err(map_err)?;
        let suggestion = self
            .ai
            .generate_playlist_ideas(&settings, key.as_deref(), &prompt)
            .await
            .map_err(map_err)?;

        let mut tracks = Vec::new();
        for query in suggestion.search_queries.iter().take(10) {
            if let Ok(found) = self.yt.search_tracks(query).await {
                if let Some(first) = found.into_iter().next() {
                    tracks.push(first);
                }
            }
        }
        Ok(AiPlaylistResponse { suggestion, tracks })
    }

    pub async fn ai_suggest_next(&self, count: Option<usize>) -> Result<Vec<Track>, String> {
        let settings = self.db.load_settings().map_err(map_err)?;
        let key = self.db.get_nvidia_api_key().map_err(map_err)?;
        let mut seed = self
            .queue
            .lock()
            .expect("queue mutex poisoned")
            .tracks()
            .to_vec();
        if seed.is_empty() {
            seed = self.db.list_history(8).map_err(map_err)?;
        }
        let queries = self
            .ai
            .suggest_next_queries(&settings, key.as_deref(), &seed, count.unwrap_or(5))
            .await
            .map_err(map_err)?;

        let mut out = Vec::new();
        for q in queries {
            if let Ok(found) = self.yt.search_tracks(&q).await {
                if let Some(first) = found.into_iter().next() {
                    out.push(first);
                }
            }
        }
        Ok(out)
    }

    pub async fn ai_analyze_lyrics(
        &self,
        track: Track,
        lyrics: String,
        target_language: Option<String>,
    ) -> Result<String, String> {
        let settings = self.db.load_settings().map_err(map_err)?;
        let key = self.db.get_nvidia_api_key().map_err(map_err)?;
        self.ai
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

    pub fn get_app_version(&self) -> String {
        self.app_version.clone()
    }

    pub async fn check_for_update(&self) -> Result<UpdateInfo, String> {
        updater::check_github_release(&self.app_version).await
    }
}
