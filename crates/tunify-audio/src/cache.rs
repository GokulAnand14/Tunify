use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_core::Stream;
use reqwest::Client;
use thiserror::Error;
use tokio::fs::{self, File};
use tokio::io::{AsyncRead, AsyncSeekExt, AsyncWriteExt, ReadBuf, SeekFrom};
use tokio::net::TcpListener;
use tokio::sync::{RwLock, oneshot, watch};
use url::Url;
use uuid::Uuid;

const MAX_INGEST_BYTES: usize = 64 * 1024 * 1024;
const MAX_YT_PROXY_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
const MAX_YT_PROXY_HEADERS_BYTES: usize = 16 * 1024;
const MAX_PROXY_REDIRECTS: usize = 4;
const MAX_REGISTERED_TARGETS: usize = 512;
const MAX_BG_PENDING: usize = 128;
const STREAM_CHUNK_SIZE: usize = 64 * 1024;
const STALE_PART_AGE: Duration = Duration::from_secs(600);
const CACHED_EXTENSIONS: &[&str] = &["m4a", "webm", "opus", "mp3", "ogg", "flac", "mp4", "wav"];
const STREAM_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("invalid video id: {0}")]
    InvalidId(String),

    #[error("upstream stream returned status {0}")]
    UpstreamStatus(u16),
}

pub type Result<T> = std::result::Result<T, CacheError>;

#[derive(Debug, Clone)]
pub struct StreamTarget {
    pub video_id: String,
    pub upstream_url: String,
    pub format: String,
    pub user_agent: Option<String>,
}

#[derive(Clone)]
pub struct AudioCache {
    dir: PathBuf,
    http: Client,
}

impl AudioCache {
    pub fn new(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        let http = Client::builder()
            .user_agent(STREAM_USER_AGENT)
            .connect_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(12)
            .tcp_nodelay(true)
            .build()
            .expect("reqwest client build failed");
        Ok(Self { dir, http })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn track_path(&self, video_id: &str, ext: &str) -> Result<PathBuf> {
        if !is_safe_id(video_id) {
            return Err(CacheError::InvalidId(video_id.to_string()));
        }
        let safe_ext = sanitize_ext(ext);
        Ok(self.dir.join(format!("{video_id}.{safe_ext}")))
    }

    pub fn find_cached(&self, video_id: &str) -> Option<PathBuf> {
        if !is_safe_id(video_id) {
            return None;
        }
        for ext in CACHED_EXTENSIONS {
            let candidate = self.dir.join(format!("{video_id}.{ext}"));
            if let Ok(meta) = std::fs::metadata(&candidate) {
                if meta.is_file() && meta.len() > 0 {
                    // Best-effort LRU touch without churning disk writes on every range chunk.
                    let should_touch = meta
                        .modified()
                        .ok()
                        .and_then(|m| m.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(60));
                    if should_touch {
                        let _ = std::fs::File::options()
                            .write(true)
                            .open(&candidate)
                            .and_then(|f| f.set_modified(SystemTime::now()));
                    }
                    return Some(candidate);
                }
            }
        }
        None
    }

    fn temp_part_path(&self, video_id: &str, safe_ext: &str) -> PathBuf {
        self.dir.join(format!(
            ".{video_id}.{safe_ext}.{}.part",
            Uuid::new_v4().simple()
        ))
    }

    pub async fn store_bytes(
        &self,
        video_id: &str,
        ext: &str,
        data: &[u8],
        max_cache_mb: u64,
    ) -> Result<PathBuf> {
        if data.is_empty() {
            return Err(CacheError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "cannot cache empty audio payload",
            )));
        }
        let safe_ext = sanitize_ext(ext);
        let target = self.track_path(video_id, safe_ext)?;
        let part_path = self.temp_part_path(video_id, safe_ext);

        let write_res: Result<()> = async {
            let mut file = File::create(&part_path).await?;
            file.write_all(data).await?;
            file.flush().await?;
            drop(file);
            fs::rename(&part_path, &target).await?;
            Ok(())
        }
        .await;

        if let Err(err) = write_res {
            let _ = fs::remove_file(&part_path).await;
            return Err(err);
        }

        let cache = self.clone();
        let max_bytes = max_cache_mb.saturating_mul(1024 * 1024);
        let _ = tokio::task::spawn_blocking(move || cache.enforce_budget(max_bytes)).await;
        Ok(target)
    }

    pub async fn ensure_cached(
        &self,
        video_id: &str,
        ext: &str,
        upstream_url: &str,
        max_cache_mb: u64,
    ) -> Result<PathBuf> {
        self.ensure_cached_with_ua(video_id, ext, upstream_url, None, max_cache_mb)
            .await
    }

    pub async fn ensure_cached_with_ua(
        &self,
        video_id: &str,
        ext: &str,
        upstream_url: &str,
        user_agent: Option<&str>,
        max_cache_mb: u64,
    ) -> Result<PathBuf> {
        let lookup_cache = self.clone();
        let lookup_id = video_id.to_string();
        if let Ok(Some(existing)) =
            tokio::task::spawn_blocking(move || lookup_cache.find_cached(&lookup_id)).await
        {
            return Ok(existing);
        }

        let safe_ext = sanitize_ext(ext);
        let target = self.track_path(video_id, safe_ext)?;
        let part_path = self.temp_part_path(video_id, safe_ext);

        let mut req = self.http.get(upstream_url);
        if let Some(ua) = user_agent {
            req = req.header(reqwest::header::USER_AGENT, ua);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            return Err(CacheError::UpstreamStatus(resp.status().as_u16()));
        }

        let write_res: Result<()> = async {
            let mut file = File::create(&part_path).await?;
            let mut resp = resp;
            while let Some(chunk) = resp.chunk().await? {
                file.write_all(&chunk).await?;
            }
            file.flush().await?;
            drop(file);
            fs::rename(&part_path, &target).await?;
            Ok(())
        }
        .await;

        if let Err(err) = write_res {
            let _ = fs::remove_file(&part_path).await;
            return Err(err);
        }

        let cache = self.clone();
        let max_bytes = max_cache_mb.saturating_mul(1024 * 1024);
        let _ = tokio::task::spawn_blocking(move || cache.enforce_budget(max_bytes)).await;
        Ok(target)
    }

    pub fn stats(&self) -> (u64, usize) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return (0, 0);
        };
        let mut bytes = 0u64;
        let mut count = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("part") {
                cleanup_stale_part(&path);
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    bytes = bytes.saturating_add(meta.len());
                    count += 1;
                }
            }
        }
        (bytes, count)
    }

    pub fn clear(&self) -> Result<()> {
        for entry in std::fs::read_dir(&self.dir)?.flatten() {
            let path = entry.path();
            if path.is_file() {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }

    fn enforce_budget(&self, max_bytes: u64) -> Result<()> {
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total = 0u64;

        for entry in std::fs::read_dir(&self.dir)?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("part") {
                cleanup_stale_part(&path);
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let len = meta.len();
                    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    total = total.saturating_add(len);
                    files.push((path, len, modified));
                }
            }
        }

        if max_bytes == 0 || total <= max_bytes {
            return Ok(());
        }

        files.sort_by_key(|(_, _, modified)| *modified);
        for (path, len, _) in files {
            if total <= max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
        Ok(())
    }
}

fn cleanup_stale_part(path: &Path) {
    let is_stale = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|mtime| mtime.elapsed().ok())
        .is_some_and(|age| age > STALE_PART_AGE);
    if is_stale {
        let _ = std::fs::remove_file(path);
    }
}

pub fn sanitize_ext(ext: &str) -> &'static str {
    match ext.trim().to_ascii_lowercase().as_str() {
        "m4a" => "m4a",
        "webm" => "webm",
        "opus" => "opus",
        "mp3" => "mp3",
        "ogg" => "ogg",
        "flac" => "flac",
        "mp4" => "mp4",
        "wav" => "wav",
        _ => "m4a",
    }
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn is_allowed_yt_proxy_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if !matches!(parsed.port(), None | Some(443)) {
        return false;
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    let trimmed_host = host.trim_start_matches('[').trim_end_matches(']');
    if trimmed_host.parse::<IpAddr>().is_ok() {
        return false;
    }
    const ALLOWED_SUFFIXES: &[&str] = &[
        "youtube.com",
        "googlevideo.com",
        "googleapis.com",
        "gstatic.com",
        "ytimg.com",
    ];
    host == "www.google.com"
        || ALLOWED_SUFFIXES
            .iter()
            .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
}

fn is_allowed_yt_proxy_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "content-type"
            | "accept"
            | "accept-language"
            | "range"
            | "user-agent"
            | "origin"
            | "referer"
            | "cookie"
            | "authorization"
    ) || lower.starts_with("x-youtube-")
        || lower.starts_with("x-goog-")
        || lower.starts_with("sec-ch-")
}

fn is_allowed_cors_origin(origin: &str) -> bool {
    if matches!(
        origin,
        "https://www.youtube.com"
            | "http://tauri.localhost"
            | "https://tauri.localhost"
            | "tauri://localhost"
            | "http://localhost"
            | "http://127.0.0.1"
    ) {
        return true;
    }
    for prefix in ["http://localhost:", "http://127.0.0.1:"] {
        if let Some(port_str) = origin.strip_prefix(prefix) {
            if !port_str.is_empty()
                && port_str.bytes().all(|b| b.is_ascii_digit())
                && port_str.parse::<u16>().is_ok_and(|p| p > 0)
            {
                return true;
            }
        }
    }
    false
}

#[derive(Clone)]
struct ProxyState {
    cache: AudioCache,
    targets: Arc<RwLock<HashMap<String, (Instant, StreamTarget)>>>,
    ephemeral: Arc<RwLock<HashMap<String, (String, Bytes)>>>,
    incognito: Arc<AtomicBool>,
    http: Client,
    stream_http: Client,
    max_cache_mb: Arc<RwLock<u64>>,
    bg_ready_tx: watch::Sender<Option<std::result::Result<(), String>>>,
    bg_pending: Arc<Mutex<HashMap<String, oneshot::Sender<std::result::Result<String, String>>>>>,
}

#[derive(Clone)]
pub struct LocalProxyServer {
    addr: SocketAddr,
    token: String,
    http: Client,
    targets: Arc<RwLock<HashMap<String, (Instant, StreamTarget)>>>,
    ephemeral: Arc<RwLock<HashMap<String, (String, Bytes)>>>,
    incognito: Arc<AtomicBool>,
    max_cache_mb: Arc<RwLock<u64>>,
    bg_ready_tx: watch::Sender<Option<std::result::Result<(), String>>>,
    bg_ready_rx: watch::Receiver<Option<std::result::Result<(), String>>>,
    bg_pending: Arc<Mutex<HashMap<String, oneshot::Sender<std::result::Result<String, String>>>>>,
}

impl LocalProxyServer {
    pub async fn start(cache: AudioCache) -> Result<Self> {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let targets = Arc::new(RwLock::new(HashMap::new()));
        let ephemeral = Arc::new(RwLock::new(HashMap::new()));
        let incognito = Arc::new(AtomicBool::new(false));
        let max_cache_mb = Arc::new(RwLock::new(1024));
        let (bg_ready_tx, bg_ready_rx) = watch::channel(None);
        let bg_pending = Arc::new(Mutex::new(HashMap::new()));
        let http = Client::builder()
            .user_agent(STREAM_USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(18))
            .pool_max_idle_per_host(12)
            .tcp_nodelay(true)
            .build()
            .expect("reqwest client build failed");
        let stream_http = Client::builder()
            .user_agent(STREAM_USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(8)
            .tcp_nodelay(true)
            .build()
            .expect("reqwest stream client build failed");
        let state = ProxyState {
            cache,
            targets: targets.clone(),
            ephemeral: ephemeral.clone(),
            incognito: incognito.clone(),
            http: http.clone(),
            stream_http,
            max_cache_mb: max_cache_mb.clone(),
            bg_ready_tx: bg_ready_tx.clone(),
            bg_pending: bg_pending.clone(),
        };

        let api_router = Router::new()
            .route(
                "/stream/{video_id}",
                get(handle_stream).options(handle_cors_preflight),
            )
            .route(
                "/cached/{video_id}",
                get(handle_check_cached).options(handle_cors_preflight),
            )
            .route(
                "/ingest/{video_id}",
                post(handle_ingest).options(handle_cors_preflight),
            )
            .route(
                "/yt-proxy",
                post(handle_yt_proxy).options(handle_cors_preflight),
            )
            .route(
                "/bg/ready",
                post(handle_bg_ready).options(handle_cors_preflight),
            )
            .route(
                "/bg/minted/{req_id}",
                post(handle_bg_minted).options(handle_cors_preflight),
            );

        let app = Router::new()
            .nest(&format!("/t/{token}"), api_router)
            .layer(DefaultBodyLimit::max(MAX_INGEST_BYTES))
            .with_state(state);

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, app).await {
                tracing::error!("local proxy server stopped: {err}");
            }
        });

        Ok(Self {
            addr,
            token,
            http,
            targets,
            ephemeral,
            incognito,
            max_cache_mb,
            bg_ready_tx,
            bg_ready_rx,
            bg_pending,
        })
    }

    pub async fn set_incognito(&self, enabled: bool) {
        self.incognito.store(enabled, Ordering::Relaxed);
        if !enabled {
            self.ephemeral.write().await.clear();
        }
    }

    pub fn is_incognito(&self) -> bool {
        self.incognito.load(Ordering::Relaxed)
    }

    pub async fn take_ephemeral(&self, video_id: &str) -> Option<(String, Bytes)> {
        self.ephemeral.write().await.remove(video_id)
    }

    pub async fn has_ephemeral(&self, video_id: &str) -> bool {
        self.ephemeral.read().await.contains_key(video_id)
    }

    pub async fn clear_ephemeral(&self) {
        self.ephemeral.write().await.clear();
    }

    pub fn reset_bg_ready(&self) {
        let _ = self.bg_ready_tx.send(None);
    }

    pub async fn wait_bg_ready(&self, timeout: Duration) -> std::result::Result<(), String> {
        let mut rx = self.bg_ready_rx.clone();
        if let Some(ref status) = *rx.borrow() {
            return status.clone();
        }
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => {
                    return Err("Timed out waiting for BotGuard worker initialization".to_string());
                }
                changed = rx.changed() => {
                    if changed.is_err() {
                        return Err("BotGuard watch channel closed".to_string());
                    }
                    if let Some(ref status) = *rx.borrow() {
                        return status.clone();
                    }
                }
            }
        }
    }

    pub fn register_bg_mint(
        &self,
        req_id: String,
    ) -> oneshot::Receiver<std::result::Result<String, String>> {
        let (tx, rx) = oneshot::channel();
        let mut guard = self.bg_pending.lock().unwrap_or_else(|e| e.into_inner());
        // Prune receivers dropped by cancelled futures.
        guard.retain(|_, pending_tx| !pending_tx.is_closed());
        if guard.len() >= MAX_BG_PENDING {
            if let Some(evict_key) = guard.keys().next().cloned() {
                guard.remove(&evict_key);
            }
        }
        guard.insert(req_id, tx);
        rx
    }

    pub fn drop_bg_mint(&self, req_id: &str) {
        self.bg_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(req_id);
    }

    pub fn set_bg_ready(&self, status: std::result::Result<(), String>) {
        let _ = self.bg_ready_tx.send(Some(status));
    }

    pub fn complete_bg_mint(&self, req_id: &str, result: std::result::Result<String, String>) {
        if let Some(tx) = self
            .bg_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(req_id)
        {
            let _ = tx.send(result);
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}/t/{}", self.addr, self.token)
    }

    pub async fn set_max_cache_mb(&self, max_mb: u64) {
        *self.max_cache_mb.write().await = max_mb;
    }

    pub async fn register_target(&self, target: StreamTarget) -> String {
        let url = format!("{}/stream/{}", self.base_url(), target.video_id);
        let mut guard = self.targets.write().await;
        if guard.len() >= MAX_REGISTERED_TARGETS && !guard.contains_key(&target.video_id) {
            if let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            }
        }
        guard.insert(target.video_id.clone(), (Instant::now(), target));
        url
    }

    /// Probes the upstream URL with a ranged GET (first 1 KB) and matching client User-Agent
    /// to verify it is a playable direct audio stream before handing `/stream/{id}` to mobile.
    pub async fn probe_stream_url(&self, url: &str) -> bool {
        self.probe_stream_url_with_ua(url, None).await
    }

    pub async fn probe_stream_url_with_ua(&self, url: &str, user_agent: Option<&str>) -> bool {
        let mut req = self
            .http
            .get(url)
            .header(reqwest::header::RANGE, "bytes=0-1023")
            .timeout(Duration::from_secs(4));
        if let Some(ua) = user_agent {
            req = req.header(reqwest::header::USER_AGENT, ua);
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                tracing::warn!(error = %err, "stream probe request failed");
                return false;
            }
        };
        let status = resp.status();
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let ok = status.is_success() && !ct.contains("text/") && !ct.contains("mpegurl");
        if !ok {
            tracing::warn!(status = status.as_u16(), content_type = %ct, "stream probe rejected");
        }
        ok
    }
}

fn with_cors_headers(req_headers: &HeaderMap, mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(header::VARY, HeaderValue::from_static("Origin"));
    if let Some(origin_val) = req_headers.get(header::ORIGIN) {
        if let Ok(origin_str) = origin_val.to_str() {
            if is_allowed_cors_origin(origin_str) {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin_val.clone());
                h.insert(
                    header::ACCESS_CONTROL_ALLOW_METHODS,
                    HeaderValue::from_static("GET, POST, OPTIONS"),
                );
                h.insert(
                    header::ACCESS_CONTROL_ALLOW_HEADERS,
                    HeaderValue::from_static(
                        "Content-Type, Range, Authorization, Accept, Accept-Language, X-Target-Url, X-Target-Method, X-Target-Headers",
                    ),
                );
                h.insert(
                    header::ACCESS_CONTROL_EXPOSE_HEADERS,
                    HeaderValue::from_static(
                        "Content-Type, Content-Length, Content-Range, Accept-Ranges, Cache-Control",
                    ),
                );
            }
        }
    }
    resp
}

async fn handle_cors_preflight(headers: HeaderMap) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !is_allowed_cors_origin(origin) {
            return with_cors_headers(&headers, StatusCode::FORBIDDEN.into_response());
        }
    }
    with_cors_headers(&headers, StatusCode::NO_CONTENT.into_response())
}

async fn handle_check_cached(
    AxumPath(video_id): AxumPath<String>,
    headers: HeaderMap,
    State(state): State<ProxyState>,
) -> Response {
    if !is_safe_id(&video_id) {
        return with_cors_headers(&headers, StatusCode::BAD_REQUEST.into_response());
    }
    let cache = state.cache.clone();
    let lookup_id = video_id.clone();
    let found = tokio::task::spawn_blocking(move || cache.find_cached(&lookup_id))
        .await
        .ok()
        .flatten()
        .is_some();
    let status = if found {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    };
    with_cors_headers(&headers, status.into_response())
}

async fn handle_bg_ready(
    headers: HeaderMap,
    State(state): State<ProxyState>,
    body: Bytes,
) -> Response {
    let parsed: serde_json::Value =
        serde_json::from_slice(&body).unwrap_or_else(|_| serde_json::json!({}));
    let ok = parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    if ok {
        tracing::info!("BotGuard helper reported ready");
        let _ = state.bg_ready_tx.send(Some(Ok(())));
    } else {
        let err = parsed
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("BotGuard initialization failed")
            .to_string();
        tracing::warn!(error = %err, "BotGuard helper initialization error");
        let _ = state.bg_ready_tx.send(Some(Err(err)));
    }
    with_cors_headers(&headers, StatusCode::OK.into_response())
}

async fn handle_bg_minted(
    AxumPath(req_id): AxumPath<String>,
    headers: HeaderMap,
    State(state): State<ProxyState>,
    body: Bytes,
) -> Response {
    let tx = state
        .bg_pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&req_id);
    if let Some(tx) = tx {
        let parsed: serde_json::Value =
            serde_json::from_slice(&body).unwrap_or_else(|_| serde_json::json!({}));
        let ok = parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        tracing::info!(req_id = %req_id, ok = ok, "BotGuard mint callback received");
        if ok {
            if let Some(token) = parsed.get("token").and_then(|v| v.as_str()) {
                let _ = tx.send(Ok(token.to_string()));
            } else {
                let _ = tx.send(Err("Missing minted token".to_string()));
            }
        } else {
            let err = parsed
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("WebPO mint failed")
                .to_string();
            let _ = tx.send(Err(err));
        }
    }
    with_cors_headers(&headers, StatusCode::OK.into_response())
}

async fn handle_ingest(
    AxumPath(video_id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    State(state): State<ProxyState>,
    body: Bytes,
) -> Response {
    if !is_safe_id(&video_id) {
        return with_cors_headers(
            &headers,
            (StatusCode::BAD_REQUEST, "invalid video id").into_response(),
        );
    }
    let ext = sanitize_ext(params.get("ext").map(String::as_str).unwrap_or("m4a"));
    if state.incognito.load(Ordering::Relaxed) {
        if body.is_empty() {
            return with_cors_headers(
                &headers,
                (StatusCode::BAD_REQUEST, "cannot ingest empty audio payload").into_response(),
            );
        }
        tracing::info!(video_id = %video_id, ext = %ext, bytes = body.len(), "ephemeral incognito ingest");
        let mut guard = state.ephemeral.write().await;
        guard.clear();
        guard.insert(video_id, (ext.to_string(), body));
        return with_cors_headers(&headers, (StatusCode::OK, "ephemeral").into_response());
    }
    let max_mb = *state.max_cache_mb.read().await;
    tracing::info!(video_id = %video_id, ext = %ext, bytes = body.len(), "cache ingest");
    match state.cache.store_bytes(&video_id, ext, &body, max_mb).await {
        Ok(path) => with_cors_headers(
            &headers,
            (StatusCode::OK, path.to_string_lossy().to_string()).into_response(),
        ),
        Err(err) => with_cors_headers(
            &headers,
            (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
        ),
    }
}

fn resolve_redirect_url(current_url: &str, location: &str) -> Option<String> {
    let base = Url::parse(current_url).ok()?;
    let next = base.join(location).ok()?;
    if is_allowed_yt_proxy_url(next.as_str()) {
        Some(next.to_string())
    } else {
        None
    }
}

async fn read_capped_bytes(
    mut upstream: reqwest::Response,
    max_bytes: usize,
) -> std::result::Result<Bytes, String> {
    if let Some(len) = upstream.content_length() {
        if len > max_bytes as u64 {
            return Err(format!("upstream response too large ({len} bytes)"));
        }
    }
    let initial = upstream
        .content_length()
        .and_then(|l| usize::try_from(l).ok())
        .map_or(0, |l| l.min(64 * 1024));
    let mut buf = Vec::with_capacity(initial);
    while let Some(chunk) = upstream
        .chunk()
        .await
        .map_err(|e| format!("read failed: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err("upstream response exceeded size limit".to_string());
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(Bytes::from(buf))
}

async fn handle_yt_proxy(
    State(state): State<ProxyState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(target_url) = headers.get("x-target-url").and_then(|v| v.to_str().ok()) else {
        return with_cors_headers(
            &headers,
            (StatusCode::BAD_REQUEST, "missing x-target-url").into_response(),
        );
    };

    if !is_allowed_yt_proxy_url(target_url) {
        return with_cors_headers(
            &headers,
            (StatusCode::FORBIDDEN, "disallowed target host").into_response(),
        );
    }

    let method_str = headers
        .get("x-target-method")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("GET");
    let method = Method::from_bytes(method_str.as_bytes()).unwrap_or(Method::GET);
    let mut req_method =
        reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);

    let mut hdr_pairs: Vec<(String, String)> = Vec::new();
    if let Some(raw_hdrs_val) = headers.get("x-target-headers") {
        if raw_hdrs_val.as_bytes().len() > MAX_YT_PROXY_HEADERS_BYTES {
            return with_cors_headers(
                &headers,
                (StatusCode::BAD_REQUEST, "x-target-headers too large").into_response(),
            );
        }
        let Ok(raw_hdrs) = raw_hdrs_val.to_str() else {
            return with_cors_headers(
                &headers,
                (StatusCode::BAD_REQUEST, "invalid x-target-headers encoding").into_response(),
            );
        };
        let Ok(serde_json::Value::Object(map)) =
            serde_json::from_str::<serde_json::Value>(raw_hdrs)
        else {
            return with_cors_headers(
                &headers,
                (
                    StatusCode::BAD_REQUEST,
                    "x-target-headers must be a JSON object",
                )
                    .into_response(),
            );
        };
        for (k, v) in map {
            let Some(val_str) = v.as_str() else {
                continue;
            };
            if !is_allowed_yt_proxy_header(&k) || val_str.contains('\r') || val_str.contains('\n') {
                continue;
            }
            hdr_pairs.push((k, val_str.to_string()));
        }
    }

    let mut current_url = target_url.to_string();
    let mut current_body = body;
    let mut final_upstream = None;

    for hop in 0..=MAX_PROXY_REDIRECTS {
        let mut hop_res = None;
        for attempt in 0..2 {
            let mut req = state.http.request(req_method.clone(), &current_url);
            for (k, v) in &hdr_pairs {
                req = req.header(k, v);
            }
            if !current_body.is_empty() {
                req = req.body(current_body.clone());
            }
            match req.send().await {
                Ok(r) => {
                    hop_res = Some(Ok(r));
                    break;
                }
                Err(err) if attempt == 0 && (err.is_connect() || err.is_timeout()) => {
                    tracing::warn!(url = %current_url, error = %err, "retrying yt_proxy after transient error");
                    continue;
                }
                Err(err) => {
                    hop_res = Some(Err(err));
                    break;
                }
            }
        }

        let upstream = match hop_res.unwrap_or_else(|| unreachable!()) {
            Ok(r) => r,
            Err(err) => {
                return with_cors_headers(
                    &headers,
                    (StatusCode::BAD_GATEWAY, format!("upstream failed: {err}")).into_response(),
                );
            }
        };

        if upstream.status().is_redirection() {
            if hop == MAX_PROXY_REDIRECTS {
                return with_cors_headers(
                    &headers,
                    (StatusCode::BAD_GATEWAY, "too many redirects").into_response(),
                );
            }
            let Some(loc) = upstream
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                final_upstream = Some(upstream);
                break;
            };
            let Some(next_url) = resolve_redirect_url(&current_url, loc) else {
                tracing::warn!(from = %current_url, location = %loc, "blocked yt_proxy redirect");
                return with_cors_headers(
                    &headers,
                    (StatusCode::FORBIDDEN, "disallowed redirect target").into_response(),
                );
            };
            let status_code = upstream.status().as_u16();
            if matches!(status_code, 301..=303) {
                req_method = reqwest::Method::GET;
                current_body = Bytes::new();
                hdr_pairs.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
            }
            current_url = next_url;
            continue;
        }

        final_upstream = Some(upstream);
        break;
    }

    let Some(upstream) = final_upstream else {
        return with_cors_headers(
            &headers,
            (StatusCode::BAD_GATEWAY, "no upstream response").into_response(),
        );
    };

    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    tracing::info!(status = status.as_u16(), url = %current_url, "yt_proxy");
    let mut builder = Response::builder().status(status);

    for (name, val) in upstream.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "content-type" | "content-range" | "accept-ranges" | "cache-control"
        ) {
            if let Ok(ax_name) = HeaderName::from_bytes(name.as_str().as_bytes()) {
                if let Ok(ax_val) = HeaderValue::from_bytes(val.as_bytes()) {
                    builder = builder.header(ax_name, ax_val);
                }
            }
        }
    }

    let resp_bytes = match read_capped_bytes(upstream, MAX_YT_PROXY_RESPONSE_BYTES).await {
        Ok(b) => b,
        Err(msg) => {
            return with_cors_headers(&headers, (StatusCode::BAD_GATEWAY, msg).into_response());
        }
    };

    let resp = builder
        .body(Body::from(resp_bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    with_cors_headers(&headers, resp)
}

async fn handle_stream(
    AxumPath(video_id): AxumPath<String>,
    headers: HeaderMap,
    State(state): State<ProxyState>,
) -> Response {
    if !is_safe_id(&video_id) {
        return with_cors_headers(
            &headers,
            (StatusCode::BAD_REQUEST, "invalid video id").into_response(),
        );
    }

    if let Some((ext, bytes)) = state.ephemeral.read().await.get(&video_id).cloned() {
        return with_cors_headers(&headers, serve_ephemeral_bytes(&bytes, &ext, &headers));
    }

    let cache = state.cache.clone();
    let lookup_id = video_id.clone();
    if let Ok(Some(cached_path)) =
        tokio::task::spawn_blocking(move || cache.find_cached(&lookup_id)).await
    {
        return with_cors_headers(&headers, serve_cached_file(&cached_path, &headers).await);
    }

    let target = state
        .targets
        .read()
        .await
        .get(&video_id)
        .map(|(_, t)| t.clone());
    let Some(target) = target else {
        return with_cors_headers(
            &headers,
            (StatusCode::NOT_FOUND, "stream not registered").into_response(),
        );
    };

    let mut current_url = target.upstream_url.clone();
    let mut final_upstream = None;
    for hop in 0..=MAX_PROXY_REDIRECTS {
        let mut req = state.stream_http.get(&current_url);
        if let Some(ua) = target.user_agent.as_deref() {
            req = req.header(reqwest::header::USER_AGENT, ua);
        }
        if let Some(range) = headers.get(header::RANGE) {
            req = req.header(header::RANGE, range);
        }

        let upstream = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                tracing::warn!(video_id = %video_id, error = %err, "upstream stream fetch failed");
                return with_cors_headers(
                    &headers,
                    (StatusCode::BAD_GATEWAY, "upstream fetch failed").into_response(),
                );
            }
        };

        if upstream.status().is_redirection() {
            if hop == MAX_PROXY_REDIRECTS {
                return with_cors_headers(
                    &headers,
                    (StatusCode::BAD_GATEWAY, "too many stream redirects").into_response(),
                );
            }
            let Some(loc) = upstream
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                final_upstream = Some(upstream);
                break;
            };
            let Some(next_url) = resolve_redirect_url(&current_url, loc) else {
                tracing::warn!(video_id = %video_id, location = %loc, "blocked stream redirect");
                return with_cors_headers(
                    &headers,
                    (StatusCode::FORBIDDEN, "disallowed redirect target").into_response(),
                );
            };
            current_url = next_url;
            continue;
        }

        final_upstream = Some(upstream);
        break;
    }

    let Some(upstream) = final_upstream else {
        return with_cors_headers(
            &headers,
            (StatusCode::BAD_GATEWAY, "no upstream response").into_response(),
        );
    };

    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let ct = upstream
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown");
    tracing::info!(video_id = %video_id, status = status.as_u16(), content_type = %ct, "proxying stream");
    if !status.is_success() {
        tracing::warn!(video_id = %video_id, status = status.as_u16(), "upstream stream returned non-success status");
    }
    let mut builder = Response::builder().status(status);

    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
    ] {
        if let Some(val) = upstream.headers().get(&name) {
            builder = builder.header(name, val);
        }
    }

    let body = Body::from_stream(upstream.bytes_stream());
    let resp = builder
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    with_cors_headers(&headers, resp)
}

fn content_type_for_ext(ext: Option<&str>) -> &'static str {
    match ext {
        Some("webm") => "audio/webm",
        Some("opus") => "audio/ogg",
        Some("ogg") => "audio/ogg",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        _ => "audio/mp4",
    }
}

enum RangeOutcome {
    Ok { start: u64, end: u64, partial: bool },
    NotSatisfiable,
}

fn resolve_byte_range(headers: &HeaderMap, total_len: u64) -> RangeOutcome {
    if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        match parse_byte_range(range_hdr, total_len) {
            Some((start, end)) => RangeOutcome::Ok {
                start,
                end,
                partial: true,
            },
            None => RangeOutcome::NotSatisfiable,
        }
    } else {
        RangeOutcome::Ok {
            start: 0,
            end: total_len.saturating_sub(1),
            partial: false,
        }
    }
}

fn build_byte_response(
    body: Body,
    total_len: u64,
    start: u64,
    end: u64,
    partial: bool,
    content_type: &'static str,
) -> Response {
    let len = if total_len == 0 { 0 } else { end - start + 1 };
    let mut resp = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, HeaderValue::from_static(content_type))
        .header(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"))
        .header(header::CONTENT_LENGTH, len.to_string());

    if partial {
        resp = resp.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total_len}"),
        );
    }

    resp.body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn serve_ephemeral_bytes(data: &Bytes, ext: &str, headers: &HeaderMap) -> Response {
    let total_len = data.len() as u64;
    let content_type = content_type_for_ext(Some(ext));
    let (start, end, partial) = match resolve_byte_range(headers, total_len) {
        RangeOutcome::Ok {
            start,
            end,
            partial,
        } => (start, end, partial),
        RangeOutcome::NotSatisfiable => {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total_len}"))],
            )
                .into_response();
        }
    };
    let slice = if total_len == 0 {
        Bytes::new()
    } else {
        data.slice(start as usize..=end as usize)
    };
    build_byte_response(
        Body::from(slice),
        total_len,
        start,
        end,
        partial,
        content_type,
    )
}

struct FileRangeStream {
    file: File,
    remaining: u64,
    buf: Vec<u8>,
}

impl FileRangeStream {
    fn new(file: File, remaining: u64) -> Self {
        Self {
            file,
            remaining,
            buf: vec![0u8; STREAM_CHUNK_SIZE.min(remaining.max(1) as usize)],
        }
    }
}

impl Stream for FileRangeStream {
    type Item = std::io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.remaining == 0 {
            return Poll::Ready(None);
        }
        let max_read = (this.buf.len() as u64).min(this.remaining) as usize;
        let mut read_buf = ReadBuf::new(&mut this.buf[..max_read]);
        match Pin::new(&mut this.file).poll_read(cx, &mut read_buf) {
            Poll::Ready(Ok(())) => {
                let filled = read_buf.filled();
                if filled.is_empty() {
                    this.remaining = 0;
                    Poll::Ready(None)
                } else {
                    this.remaining = this.remaining.saturating_sub(filled.len() as u64);
                    Poll::Ready(Some(Ok(Bytes::copy_from_slice(filled))))
                }
            }
            Poll::Ready(Err(err)) => {
                this.remaining = 0;
                Poll::Ready(Some(Err(err)))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

async fn serve_cached_file(path: &Path, headers: &HeaderMap) -> Response {
    let Ok(mut file) = File::open(path).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "cache open failed").into_response();
    };
    let Ok(meta) = file.metadata().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "cache metadata failed").into_response();
    };
    let total_len = meta.len();
    let content_type = content_type_for_ext(path.extension().and_then(|e| e.to_str()));

    let (start, end, partial) = match resolve_byte_range(headers, total_len) {
        RangeOutcome::Ok {
            start,
            end,
            partial,
        } => (start, end, partial),
        RangeOutcome::NotSatisfiable => {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total_len}"))],
            )
                .into_response();
        }
    };

    let len = if total_len == 0 { 0 } else { end - start + 1 };

    if len > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, "seek failed").into_response();
    }

    let body = if len == 0 {
        Body::empty()
    } else {
        Body::from_stream(FileRangeStream::new(file, len))
    };

    build_byte_response(body, total_len, start, end, partial, content_type)
}

fn parse_byte_range(header_val: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header_val.strip_prefix("bytes=")?;
    let (start_str, end_str) = spec.split_once('-')?;
    let start: u64 = start_str.parse().ok()?;
    let end: u64 = if end_str.is_empty() {
        total_len - 1
    } else {
        end_str.parse::<u64>().ok()?.min(total_len - 1)
    };
    if start > end || start >= total_len {
        return None;
    }
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_video_ids_against_path_traversal() {
        let dir = std::env::temp_dir().join("tunify_cache_test_id");
        let cache = AudioCache::new(&dir).unwrap();
        assert!(cache.track_path("../etc/passwd", "m4a").is_err());
        assert!(cache.track_path("dQw4w9WgXcQ", "m4a").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_http_byte_ranges() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_byte_range("bytes=1000-1001", 1000), None);
    }

    #[test]
    fn enforces_yt_proxy_allowlist() {
        assert!(is_allowed_yt_proxy_url(
            "https://www.youtube.com/youtubei/v1/player"
        ));
        assert!(is_allowed_yt_proxy_url(
            "https://rr3---sn-gwpa.googlevideo.com/videoplayback"
        ));
        assert!(is_allowed_yt_proxy_url(
            "https://jnn-pa.googleapis.com/$rpc/google.internal.waa.v1.Waa/GenerateIT"
        ));
        assert!(!is_allowed_yt_proxy_url("http://127.0.0.1:8080/admin"));
        assert!(!is_allowed_yt_proxy_url("https://127.0.0.1/secret"));
        assert!(!is_allowed_yt_proxy_url("https://[::1]/secret"));
        assert!(!is_allowed_yt_proxy_url(
            "https://user:pass@www.youtube.com/youtubei/v1/player"
        ));
        assert!(!is_allowed_yt_proxy_url(
            "https://www.youtube.com:8443/youtubei/v1/player"
        ));
        assert!(!is_allowed_yt_proxy_url("https://evil.example.com/steal"));
    }

    #[test]
    fn sanitizes_ext_and_blocks_redirect_to_disallowed_host() {
        let dir = std::env::temp_dir().join(format!("tunify_ext_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir).unwrap();
        let p = cache.track_path("valid123", "../../evil").unwrap();
        assert_eq!(p.extension().and_then(|s| s.to_str()), Some("m4a"));
        assert_eq!(sanitize_ext("OPUS"), "opus");
        assert_eq!(sanitize_ext("exe"), "m4a");
        assert!(
            resolve_redirect_url(
                "https://www.youtube.com/test",
                "https://127.0.0.1:8080/steal"
            )
            .is_none()
        );
        assert!(
            resolve_redirect_url(
                "https://www.youtube.com/test",
                "https://rr1---sn-abc.googlevideo.com/videoplayback"
            )
            .is_some()
        );
        assert!(
            resolve_redirect_url(
                "https://www.youtube.com/test",
                "http://www.youtube.com/downgrade"
            )
            .is_none()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforce_budget_handles_overflow_safely() {
        let dir = std::env::temp_dir().join(format!("tunify_budget_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir).unwrap();
        let max_bytes = u64::MAX.saturating_mul(1024 * 1024);
        assert_eq!(max_bytes, u64::MAX);
        assert!(cache.enforce_budget(max_bytes).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cors_and_header_allowlists_are_strict() {
        assert!(is_allowed_cors_origin("https://www.youtube.com"));
        assert!(is_allowed_cors_origin("http://tauri.localhost"));
        assert!(is_allowed_cors_origin("http://localhost:5173"));
        assert!(is_allowed_cors_origin("http://127.0.0.1:1420"));
        assert!(!is_allowed_cors_origin("https://evil.example.com"));
        assert!(!is_allowed_cors_origin("http://localhost:0"));
        assert!(!is_allowed_cors_origin("http://localhost:1234/evil"));
        assert!(!is_allowed_cors_origin("http://localhost.evil.com"));

        assert!(is_allowed_yt_proxy_header("Content-Type"));
        assert!(is_allowed_yt_proxy_header("X-YouTube-Client-Name"));
        assert!(is_allowed_yt_proxy_header("x-goog-visitor-id"));
        assert!(is_allowed_yt_proxy_header("sec-ch-ua"));
        assert!(!is_allowed_yt_proxy_header("host"));
        assert!(!is_allowed_yt_proxy_header("x-forwarded-for"));
    }

    #[tokio::test]
    async fn unauthenticated_root_returns_404_and_tokenized_routes_work() {
        let dir = std::env::temp_dir().join(format!("tunify_auth_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir).unwrap();
        let proxy = LocalProxyServer::start(cache).await.unwrap();
        let client = Client::builder().no_proxy().build().unwrap();

        let root_addr = format!("http://{}", proxy.addr);
        assert_eq!(
            client
                .get(format!("{root_addr}/cached/abc123"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client
                .get(format!("{root_addr}/health"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            client
                .post(format!("{root_addr}/yt-proxy"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );

        let token_res = client
            .get(format!("{}/cached/abc123", proxy.base_url()))
            .header(reqwest::header::ORIGIN, "https://www.youtube.com")
            .send()
            .await
            .unwrap();
        assert_eq!(token_res.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            token_res
                .headers()
                .get(reqwest::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("https://www.youtube.com")
        );
        assert!(
            token_res
                .headers()
                .get("access-control-allow-private-network")
                .is_none()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn streaming_cached_file_supports_range_and_no_origin_omits_acao() {
        let dir = std::env::temp_dir().join(format!("tunify_stream_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir).unwrap();
        let proxy = LocalProxyServer::start(cache.clone()).await.unwrap();
        let client = Client::builder().no_proxy().build().unwrap();

        let payload: Vec<u8> = (0..200_000usize).map(|i| (i % 251) as u8).collect();
        cache
            .store_bytes("stream123", "m4a", &payload, 64)
            .await
            .unwrap();

        let full = client
            .get(format!("{}/stream/stream123", proxy.base_url()))
            .send()
            .await
            .unwrap();
        assert_eq!(full.status(), StatusCode::OK);
        assert!(
            full.headers()
                .get(reqwest::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none()
        );
        assert_eq!(full.bytes().await.unwrap().as_ref(), payload.as_slice());

        let ranged = client
            .get(format!("{}/stream/stream123", proxy.base_url()))
            .header(reqwest::header::RANGE, "bytes=1000-2023")
            .send()
            .await
            .unwrap();
        assert_eq!(ranged.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(ranged.bytes().await.unwrap().as_ref(), &payload[1000..2024]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn incognito_ingest_stays_in_memory_and_clears_on_disable() {
        let dir =
            std::env::temp_dir().join(format!("tunify_incognito_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir).unwrap();
        let proxy = LocalProxyServer::start(cache.clone()).await.unwrap();
        let client = Client::builder().no_proxy().build().unwrap();

        proxy.set_incognito(true).await;
        assert!(proxy.is_incognito());

        let payload = b"0123456789abcdef".to_vec();
        let ingest = client
            .post(format!("{}/ingest/incog123?ext=webm", proxy.base_url()))
            .body(payload.clone())
            .send()
            .await
            .unwrap();
        let ingest_status = ingest.status();
        let ingest_body = ingest.text().await.unwrap_or_default();
        assert_eq!(
            ingest_status,
            StatusCode::OK,
            "ingest failed: {ingest_body}"
        );
        assert!(cache.find_cached("incog123").is_none());
        assert_eq!(cache.stats(), (0, 0));

        let full = client
            .get(format!("{}/stream/incog123", proxy.base_url()))
            .send()
            .await
            .unwrap();
        assert_eq!(full.status(), StatusCode::OK);
        assert_eq!(full.bytes().await.unwrap().as_ref(), payload.as_slice());

        let ranged = client
            .get(format!("{}/stream/incog123", proxy.base_url()))
            .header(reqwest::header::RANGE, "bytes=2-5")
            .send()
            .await
            .unwrap();
        assert_eq!(ranged.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(ranged.bytes().await.unwrap().as_ref(), b"2345");

        proxy.set_incognito(false).await;
        assert!(!proxy.is_incognito());
        assert!(!proxy.has_ephemeral("incog123").await);

        let after_disable = client
            .get(format!("{}/stream/incog123", proxy.base_url()))
            .send()
            .await
            .unwrap();
        assert_eq!(after_disable.status(), StatusCode::NOT_FOUND);

        let normal_ingest = client
            .post(format!("{}/ingest/normal123?ext=m4a", proxy.base_url()))
            .body(payload)
            .send()
            .await
            .unwrap();
        assert_eq!(normal_ingest.status(), StatusCode::OK);
        assert!(cache.find_cached("normal123").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
