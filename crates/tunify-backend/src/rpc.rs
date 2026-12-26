use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tunify_core::{AppSettings, Track};
use url::Url;

/// Raised RPC body limit so large `import_library_json` payloads succeed.
const MAX_RPC_BODY_BYTES: usize = 16 * 1024 * 1024;

use crate::engine::{
    AUDIO_LEVEL_EVENT, AudioLevelPayload, PLAYBACK_EVENT, SABR_REQUIRED_EVENT, SabrRequiredPayload,
    TunifyEngine,
};

#[derive(Clone, Serialize)]
pub struct EventEnvelope {
    pub event: String,
    pub payload: serde_json::Value,
}

#[derive(Clone)]
pub struct RpcServerHandle {
    pub addr: SocketAddr,
    pub token: String,
    events_tx: broadcast::Sender<String>,
}

impl RpcServerHandle {
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn publish_event<T: Serialize>(&self, event: &str, payload: &T) {
        if let Ok(val) = serde_json::to_value(payload) {
            if let Ok(text) = serde_json::to_string(&EventEnvelope {
                event: event.to_string(),
                payload: val,
            }) {
                let _ = self.events_tx.send(text);
            }
        }
    }

    pub fn emit_playback(&self, state: &tunify_core::PlaybackState) {
        self.publish_event(PLAYBACK_EVENT, state);
    }

    pub fn emit_sabr_required(&self, payload: &SabrRequiredPayload) {
        self.publish_event(SABR_REQUIRED_EVENT, payload);
    }

    pub fn emit_audio_level(&self, payload: &AudioLevelPayload) {
        self.publish_event(AUDIO_LEVEL_EVENT, payload);
    }
}

#[derive(Clone)]
struct RpcState {
    engine: Arc<TunifyEngine>,
    token: String,
    events_tx: broadcast::Sender<String>,
}

pub struct TunifyRpcServer;

impl TunifyRpcServer {
    pub fn create_broadcaster() -> broadcast::Sender<String> {
        let (tx, _) = broadcast::channel(128);
        tx
    }

    pub async fn start_with_broadcaster(
        engine: Arc<TunifyEngine>,
        events_tx: broadcast::Sender<String>,
    ) -> Result<RpcServerHandle, String> {
        let mut raw_token = [0u8; 32];
        rand::rng().fill_bytes(&mut raw_token);
        let token = raw_token
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();

        let state = RpcState {
            engine,
            token: token.clone(),
            events_tx: events_tx.clone(),
        };

        let app = Router::new()
            .route(
                "/api/rpc/{command}",
                post(handle_rpc)
                    .options(handle_preflight)
                    .layer(DefaultBodyLimit::max(MAX_RPC_BODY_BYTES)),
            )
            .route("/api/ws", get(handle_ws).options(handle_preflight))
            .with_state(state);

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("failed to bind Tunify RPC listener: {e}"))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("failed to read Tunify RPC local addr: {e}"))?;

        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, app).await {
                tracing::error!("Tunify RPC server stopped: {err}");
            }
        });

        Ok(RpcServerHandle {
            addr,
            token,
            events_tx,
        })
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_allowed_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if matches!(
        trimmed,
        "tauri://localhost"
            | "http://tauri.localhost"
            | "https://tauri.localhost"
            | "capacitor://localhost"
            | "ionic://localhost"
            | "http://localhost"
            | "https://localhost"
            | "http://127.0.0.1"
            | "https://127.0.0.1"
    ) {
        return true;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || (parsed.path() != "" && parsed.path() != "/")
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    matches!(
        parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
        Some("localhost") | Some("127.0.0.1") | Some("[::1]")
    )
}

fn with_cors_headers(req_headers: &HeaderMap, mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(header::VARY, HeaderValue::from_static("Origin"));
    if let Some(origin_raw) = req_headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if is_allowed_origin(origin_raw) {
            if let Ok(val) = HeaderValue::from_str(origin_raw.trim()) {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
                h.insert(
                    header::ACCESS_CONTROL_ALLOW_METHODS,
                    HeaderValue::from_static("GET, POST, OPTIONS"),
                );
                h.insert(
                    header::ACCESS_CONTROL_ALLOW_HEADERS,
                    HeaderValue::from_static("Content-Type, X-Tunify-Token"),
                );
            }
        }
    }
    resp
}

async fn handle_preflight(headers: HeaderMap) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !is_allowed_origin(origin) {
            return with_cors_headers(&headers, StatusCode::FORBIDDEN.into_response());
        }
    }
    with_cors_headers(&headers, StatusCode::NO_CONTENT.into_response())
}

fn ok_json<T: Serialize>(req_headers: &HeaderMap, res: Result<T, String>) -> Response {
    match res {
        Ok(val) => match serde_json::to_vec(&val) {
            Ok(bytes) => with_cors_headers(
                req_headers,
                (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "application/json")],
                    bytes,
                )
                    .into_response(),
            ),
            Err(err) => with_cors_headers(
                req_headers,
                (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
            ),
        },
        Err(msg) => with_cors_headers(req_headers, (StatusCode::BAD_REQUEST, msg).into_response()),
    }
}

fn parse_args<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, String> {
    let slice = if body.is_empty() {
        b"{}".as_slice()
    } else {
        body
    };
    serde_json::from_slice(slice).map_err(|e| format!("invalid RPC arguments: {e}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryArg {
    query: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoIdArg {
    video_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PayloadJsonArg {
    payload_json: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportPlaylistArg {
    url_or_id: String,
    playlist_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayTrackArg {
    track: Track,
    queue: Option<Vec<Track>>,
    start_index: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplaceQueueArg {
    track: Track,
    upcoming: Vec<Track>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitIngestedArg {
    track: Track,
    codec: String,
    bitrate_kbps: u32,
    source_host: String,
    loudness_db: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportErrorArg {
    track_id: String,
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeekArg {
    position_secs: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VolumeArg {
    volume: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnqueueArg {
    track: Track,
    #[serde(default)]
    play_next: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexArg {
    index: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveQueueArg {
    from_index: usize,
    to_index: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnabledArg {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MobileSyncArg {
    position_secs: Option<f64>,
    duration_secs: Option<f64>,
    ended: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackArg {
    track: Track,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LimitArg {
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatePlaylistArg {
    name: String,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistIdArg {
    playlist_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddToPlaylistArg {
    playlist_id: String,
    track: Track,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoveFromPlaylistArg {
    playlist_id: String,
    position: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportSpotifyCsvArg {
    csv_content: String,
    playlist_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplacePlaylistTrackArg {
    playlist_id: String,
    position: usize,
    track: Track,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportJsonArg {
    json: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateSettingsArg {
    settings: AppSettings,
    nvidia_api_key: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromptArg {
    prompt: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CountArg {
    count: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnalyzeLyricsArg {
    track: Track,
    lyrics: String,
    target_language: Option<String>,
}

async fn handle_rpc(
    AxumPath(command): AxumPath<String>,
    State(state): State<RpcState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let supplied = headers
        .get("x-tunify-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !constant_time_eq(supplied, &state.token) {
        return with_cors_headers(
            &headers,
            (StatusCode::UNAUTHORIZED, "unauthorized").into_response(),
        );
    }

    let engine = &state.engine;
    match command.as_str() {
        "search_music" => {
            let args: QueryArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.search_music(args.query).await)
        }
        "get_search_suggestions" => {
            let args: QueryArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.get_search_suggestions(args.query).await)
        }
        "get_proxy_base_url" => ok_json(&headers, Ok(engine.get_proxy_base_url())),
        "mint_po_token" => {
            let args: VideoIdArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.mint_po_token(args.video_id).await)
        }
        "extract_watch_sabr" => {
            let args: VideoIdArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.extract_watch_sabr(args.video_id).await)
        }
        "sabr_fetch" => {
            let args: PayloadJsonArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.sabr_fetch(args.payload_json).await)
        }
        "get_home_recommendations" => ok_json(&headers, engine.get_home_recommendations().await),
        "get_track_radio" => {
            let args: VideoIdArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.get_track_radio(args.video_id).await)
        }
        "import_youtube_playlist" => {
            let args: ImportPlaylistArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .import_youtube_playlist(args.url_or_id, args.playlist_name)
                    .await,
            )
        }
        "import_spotify_playlist" => {
            let args: ImportPlaylistArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .import_spotify_playlist(args.url_or_id, args.playlist_name)
                    .await,
            )
        }
        "import_spotify_csv" => {
            let args: ImportSpotifyCsvArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .import_spotify_csv(args.csv_content, args.playlist_name)
                    .await,
            )
        }
        "sync_spotify_playlist" => {
            let args: PlaylistIdArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine.sync_spotify_playlist(args.playlist_id).await,
            )
        }
        "play_track" => {
            let args: PlayTrackArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .play_track(args.track, args.queue, args.start_index)
                    .await,
            )
        }
        "replace_queue_preserving_current" => {
            let args: ReplaceQueueArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .replace_queue_preserving_current(args.track, args.upcoming)
                    .await,
            )
        }
        "commit_ingested_track" => {
            let args: CommitIngestedArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .commit_ingested_track(
                        args.track,
                        args.codec,
                        args.bitrate_kbps,
                        args.source_host,
                        args.loudness_db,
                    )
                    .await,
            )
        }
        "report_playback_error" => {
            let args: ReportErrorArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .report_playback_error(args.track_id, args.message)
                    .await,
            )
        }
        "toggle_play_pause" => ok_json(&headers, engine.toggle_play_pause().await),
        "next_track" => ok_json(&headers, engine.next_track().await),
        "previous_track" => ok_json(&headers, engine.previous_track().await),
        "seek_to" => {
            let args: SeekArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.seek_to(args.position_secs).await)
        }
        "set_volume" => {
            let args: VolumeArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.set_volume(args.volume).await)
        }
        "toggle_shuffle" => ok_json(&headers, engine.toggle_shuffle().await),
        "cycle_repeat" => ok_json(&headers, engine.cycle_repeat().await),
        "enqueue_track" => {
            let args: EnqueueArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine.enqueue_track(args.track, args.play_next).await,
            )
        }
        "remove_from_queue" => {
            let args: IndexArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.remove_from_queue(args.index).await)
        }
        "move_queue_item" => {
            let args: MoveQueueArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine.move_queue_item(args.from_index, args.to_index).await,
            )
        }
        "clear_queue" => ok_json(&headers, engine.clear_queue().await),
        "get_playback_state" => ok_json(&headers, Ok(engine.get_playback_state())),
        "set_incognito_mode" => {
            let args: EnabledArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.set_incognito_mode(args.enabled).await)
        }
        "mobile_sync_audio" => {
            let args: MobileSyncArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .mobile_sync_audio(args.position_secs, args.duration_secs, args.ended)
                    .await,
            )
        }
        "toggle_like" => {
            let args: TrackArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.toggle_like(args.track).await)
        }
        "list_liked_tracks" => ok_json(&headers, engine.list_liked_tracks().await),
        "list_history" => {
            let args: LimitArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.list_history(args.limit).await)
        }
        "list_playlists" => ok_json(&headers, engine.list_playlists().await),
        "create_playlist" => {
            let args: CreatePlaylistArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine.create_playlist(args.name, args.description).await,
            )
        }
        "delete_playlist" => {
            let args: PlaylistIdArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.delete_playlist(args.playlist_id).await)
        }
        "get_playlist_detail" => {
            let args: PlaylistIdArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.get_playlist_detail(args.playlist_id).await)
        }
        "add_track_to_playlist" => {
            let args: AddToPlaylistArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .add_track_to_playlist(args.playlist_id, args.track)
                    .await,
            )
        }
        "remove_track_from_playlist" => {
            let args: RemoveFromPlaylistArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .remove_track_from_playlist(args.playlist_id, args.position)
                    .await,
            )
        }
        "replace_playlist_track" => {
            let args: ReplacePlaylistTrackArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .replace_playlist_track(args.playlist_id, args.position, args.track)
                    .await,
            )
        }
        "export_library_json" => ok_json(&headers, engine.export_library_json().await),
        "import_library_json" => {
            let args: ImportJsonArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.import_library_json(args.json).await)
        }
        "fetch_lyrics" => {
            let args: TrackArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.fetch_lyrics(args.track).await)
        }
        "get_settings" => ok_json(&headers, engine.get_settings().await),
        "update_settings" => {
            let args: UpdateSettingsArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .update_settings(args.settings, args.nvidia_api_key)
                    .await,
            )
        }
        "clear_nvidia_api_key" => ok_json(&headers, engine.clear_nvidia_api_key().await),
        "get_transparency_snapshot" => ok_json(&headers, engine.get_transparency_snapshot().await),
        "clear_audio_cache" => ok_json(&headers, engine.clear_audio_cache().await),
        "clear_listening_history" => ok_json(&headers, engine.clear_listening_history().await),
        "clear_library_data" => ok_json(&headers, engine.clear_library_data().await),
        "factory_reset_app" => ok_json(&headers, engine.factory_reset_app().await),
        "ai_test_connection" => ok_json(&headers, engine.ai_test_connection().await),
        "ai_generate_playlist" => {
            let args: PromptArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.ai_generate_playlist(args.prompt).await)
        }
        "ai_suggest_next" => {
            let args: CountArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(&headers, engine.ai_suggest_next(args.count).await)
        }
        "ai_analyze_lyrics" => {
            let args: AnalyzeLyricsArg = match parse_args(&body) {
                Ok(a) => a,
                Err(e) => return ok_json::<()>(&headers, Err(e)),
            };
            ok_json(
                &headers,
                engine
                    .ai_analyze_lyrics(args.track, args.lyrics, args.target_language)
                    .await,
            )
        }
        "get_app_version" => ok_json(&headers, Ok(engine.get_app_version())),
        "check_for_update" => ok_json(&headers, engine.check_for_update().await),
        other => with_cors_headers(
            &headers,
            (StatusCode::NOT_FOUND, format!("unknown command: {other}")).into_response(),
        ),
    }
}

async fn handle_ws(
    ws: WebSocketUpgrade,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    State(state): State<RpcState>,
) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !is_allowed_origin(origin) {
            return with_cors_headers(&headers, StatusCode::FORBIDDEN.into_response());
        }
    }
    let supplied = params.get("token").map(String::as_str).unwrap_or("");
    if !constant_time_eq(supplied, &state.token) {
        return with_cors_headers(
            &headers,
            (StatusCode::UNAUTHORIZED, "unauthorized").into_response(),
        );
    }
    ws.on_upgrade(move |socket| serve_ws(socket, state))
}

async fn serve_ws(mut socket: WebSocket, state: RpcState) {
    let mut rx = state.events_tx.subscribe();
    let initial = state.engine.get_playback_state();
    if let Ok(val) = serde_json::to_value(&initial) {
        if let Ok(text) = serde_json::to_string(&EventEnvelope {
            event: PLAYBACK_EVENT.to_string(),
            payload: val,
        }) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }

    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(msg) => {
                        if socket.send(Message::Text(msg.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            inbound = socket.recv() => {
                match inbound {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(p))) => {
                        if socket.send(Message::Pong(p)).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cors_allowlist_accepts_only_local_app_origins() {
        assert!(is_allowed_origin("tauri://localhost"));
        assert!(is_allowed_origin("http://tauri.localhost"));
        assert!(is_allowed_origin("https://tauri.localhost"));
        assert!(is_allowed_origin("capacitor://localhost"));
        assert!(is_allowed_origin("http://localhost"));
        assert!(is_allowed_origin("http://localhost:1420"));
        assert!(is_allowed_origin("http://127.0.0.1:5173"));
        assert!(is_allowed_origin("https://127.0.0.1"));

        assert!(!is_allowed_origin("https://evil.example"));
        assert!(!is_allowed_origin("http://localhost.evil.example"));
        assert!(!is_allowed_origin("http://user:pass@localhost:1420"));
        assert!(!is_allowed_origin("http://localhost:1420/path"));
        assert!(!is_allowed_origin("null"));
        assert!(!is_allowed_origin("*"));
    }

    #[test]
    fn cors_response_echoes_allowed_origin_and_sets_vary() {
        let mut req = HeaderMap::new();
        req.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://localhost:1420"),
        );
        let resp = with_cors_headers(&req, StatusCode::OK.into_response());
        assert_eq!(
            resp.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("http://localhost:1420")
        );
        assert_eq!(
            resp.headers()
                .get(header::VARY)
                .and_then(|v| v.to_str().ok()),
            Some("Origin")
        );
        assert!(
            resp.headers()
                .get("access-control-allow-private-network")
                .is_none()
        );

        let mut evil = HeaderMap::new();
        evil.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        let evil_resp = with_cors_headers(&evil, StatusCode::OK.into_response());
        assert!(
            evil_resp
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none()
        );
    }

    #[test]
    fn constant_time_eq_checks_exact_match() {
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc12"));
        assert!(!constant_time_eq("", "a"));
    }
}
