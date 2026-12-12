use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, options, post};
use reqwest::Client;
use thiserror::Error;
use tokio::fs::{self, File};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom};
use tokio::net::TcpListener;
use tokio::sync::{RwLock, oneshot, watch};
use url::Url;

const MAX_INGEST_BYTES: usize = 64 * 1024 * 1024;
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
            .connect_timeout(Duration::from_secs(8))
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
        let safe_ext = if ext.chars().all(|c| c.is_ascii_alphanumeric()) && !ext.is_empty() {
            ext
        } else {
            "m4a"
        };
        Ok(self.dir.join(format!("{video_id}.{safe_ext}")))
    }

    pub fn find_cached(&self, video_id: &str) -> Option<PathBuf> {
        if !is_safe_id(video_id) {
            return None;
        }
        for ext in ["m4a", "webm", "ogg", "mp3", "flac"] {
            let candidate = self.dir.join(format!("{video_id}.{ext}"));
            if let Ok(meta) = std::fs::metadata(&candidate) {
                if meta.is_file() && meta.len() > 0 {
                    return Some(candidate);
                }
            }
        }
        None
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
        let target = self.track_path(video_id, ext)?;
        let part_path = target.with_extension(format!("{ext}.part"));

        let mut file = File::create(&part_path).await?;
        file.write_all(data).await?;
        file.flush().await?;
        drop(file);

        fs::rename(&part_path, &target).await?;
        let _ = self.enforce_budget(max_cache_mb * 1024 * 1024);
        Ok(target)
    }

    pub async fn ensure_cached(
        &self,
        video_id: &str,
        ext: &str,
        upstream_url: &str,
        max_cache_mb: u64,
    ) -> Result<PathBuf> {
        if let Some(existing) = self.find_cached(video_id) {
            return Ok(existing);
        }

        let target = self.track_path(video_id, ext)?;
        let part_path = target.with_extension(format!("{ext}.part"));

        let resp = self.http.get(upstream_url).send().await?;
        if !resp.status().is_success() {
            return Err(CacheError::UpstreamStatus(resp.status().as_u16()));
        }

        let mut file = File::create(&part_path).await?;
        let mut resp = resp;
        while let Some(chunk) = resp.chunk().await? {
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        drop(file);

        fs::rename(&part_path, &target).await?;
        let _ = self.enforce_budget(max_cache_mb * 1024 * 1024);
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
        if max_bytes == 0 {
            return Ok(());
        }
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total = 0u64;

        for entry in std::fs::read_dir(&self.dir)?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("part") {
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

        if total <= max_bytes {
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
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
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

#[derive(Clone)]
struct ProxyState {
    cache: AudioCache,
    targets: Arc<RwLock<HashMap<String, StreamTarget>>>,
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
    http: Client,
    targets: Arc<RwLock<HashMap<String, StreamTarget>>>,
    ephemeral: Arc<RwLock<HashMap<String, (String, Bytes)>>>,
    incognito: Arc<AtomicBool>,
    max_cache_mb: Arc<RwLock<u64>>,
    bg_ready_tx: watch::Sender<Option<std::result::Result<(), String>>>,
    bg_ready_rx: watch::Receiver<Option<std::result::Result<(), String>>>,
    bg_pending: Arc<Mutex<HashMap<String, oneshot::Sender<std::result::Result<String, String>>>>>,
}

impl LocalProxyServer {
    pub async fn start(cache: AudioCache) -> Result<Self> {
        let targets = Arc::new(RwLock::new(HashMap::new()));
        let ephemeral = Arc::new(RwLock::new(HashMap::new()));
        let incognito = Arc::new(AtomicBool::new(false));
        let max_cache_mb = Arc::new(RwLock::new(1024));
        let (bg_ready_tx, bg_ready_rx) = watch::channel(None);
        let bg_pending = Arc::new(Mutex::new(HashMap::new()));
        let http = Client::builder()
            .user_agent(STREAM_USER_AGENT)
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(20))
            .build()
            .expect("reqwest client build failed");
        let stream_http = Client::builder()
            .user_agent(STREAM_USER_AGENT)
            .connect_timeout(Duration::from_secs(8))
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

        let app = Router::new()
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
            )
            .route("/health", options(handle_cors_preflight))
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
        self.bg_pending
            .lock()
            .expect("bg_pending mutex poisoned")
            .insert(req_id, tx);
        rx
    }

    pub fn drop_bg_mint(&self, req_id: &str) {
        self.bg_pending
            .lock()
            .expect("bg_pending mutex poisoned")
            .remove(req_id);
    }

    pub fn set_bg_ready(&self, status: std::result::Result<(), String>) {
        let _ = self.bg_ready_tx.send(Some(status));
    }

    pub fn complete_bg_mint(&self, req_id: &str, result: std::result::Result<String, String>) {
        if let Some(tx) = self
            .bg_pending
            .lock()
            .expect("bg_pending mutex poisoned")
            .remove(req_id)
        {
            let _ = tx.send(result);
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub async fn set_max_cache_mb(&self, max_mb: u64) {
        *self.max_cache_mb.write().await = max_mb;
    }

    pub async fn register_target(&self, target: StreamTarget) -> String {
        let url = format!("{}/stream/{}", self.base_url(), target.video_id);
        self.targets
            .write()
            .await
            .insert(target.video_id.clone(), target);
        url
    }

    /// Probes the upstream URL with a standard GET (headers only) to verify it is a playable
    /// direct audio stream before handing `/stream/{id}` to the mobile audio player.
    pub async fn probe_stream_url(&self, url: &str) -> bool {
        let resp = match self
            .http
            .get(url)
            .timeout(Duration::from_secs(4))
            .send()
            .await
        {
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

fn with_cors_headers(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("*"),
    );
    h.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("*"),
    );
    h.insert(
        HeaderName::from_static("access-control-allow-private-network"),
        HeaderValue::from_static("true"),
    );
    resp
}

async fn handle_cors_preflight() -> Response {
    with_cors_headers(StatusCode::NO_CONTENT.into_response())
}

async fn handle_check_cached(
    AxumPath(video_id): AxumPath<String>,
    State(state): State<ProxyState>,
) -> Response {
    if !is_safe_id(&video_id) {
        return with_cors_headers(StatusCode::BAD_REQUEST.into_response());
    }
    let status = if state.cache.find_cached(&video_id).is_some() {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    };
    with_cors_headers(status.into_response())
}

async fn handle_bg_ready(State(state): State<ProxyState>, body: Bytes) -> Response {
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
    with_cors_headers(StatusCode::OK.into_response())
}

async fn handle_bg_minted(
    AxumPath(req_id): AxumPath<String>,
    State(state): State<ProxyState>,
    body: Bytes,
) -> Response {
    let tx = state
        .bg_pending
        .lock()
        .expect("bg_pending mutex poisoned")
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
    with_cors_headers(StatusCode::OK.into_response())
}

async fn handle_ingest(
    AxumPath(video_id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<ProxyState>,
    body: Bytes,
) -> Response {
    if !is_safe_id(&video_id) {
        return with_cors_headers((StatusCode::BAD_REQUEST, "invalid video id").into_response());
    }
    let ext = params.get("ext").map(String::as_str).unwrap_or("m4a");
    if state.incognito.load(Ordering::Relaxed) {
        if body.is_empty() {
            return with_cors_headers(
                (StatusCode::BAD_REQUEST, "cannot ingest empty audio payload").into_response(),
            );
        }
        tracing::info!(video_id = %video_id, ext = %ext, bytes = body.len(), "ephemeral incognito ingest");
        let mut guard = state.ephemeral.write().await;
        guard.clear();
        guard.insert(video_id, (ext.to_string(), body));
        return with_cors_headers((StatusCode::OK, "ephemeral").into_response());
    }
    let max_mb = *state.max_cache_mb.read().await;
    tracing::info!(video_id = %video_id, ext = %ext, bytes = body.len(), "cache ingest");
    match state.cache.store_bytes(&video_id, ext, &body, max_mb).await {
        Ok(path) => {
            with_cors_headers((StatusCode::OK, path.to_string_lossy().to_string()).into_response())
        }
        Err(err) => {
            with_cors_headers((StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response())
        }
    }
}

async fn handle_yt_proxy(
    State(state): State<ProxyState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(target_url) = headers.get("x-target-url").and_then(|v| v.to_str().ok()) else {
        return with_cors_headers(
            (StatusCode::BAD_REQUEST, "missing x-target-url").into_response(),
        );
    };

    if !is_allowed_yt_proxy_url(target_url) {
        return with_cors_headers(
            (StatusCode::FORBIDDEN, "disallowed target host").into_response(),
        );
    }

    let method_str = headers
        .get("x-target-method")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("GET");
    let method = Method::from_bytes(method_str.as_bytes()).unwrap_or(Method::GET);
    let req_method =
        reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);

    let mut hdr_pairs: Vec<(String, String)> = Vec::new();
    if let Some(raw_hdrs) = headers
        .get("x-target-headers")
        .and_then(|v| v.to_str().ok())
    {
        if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(raw_hdrs) {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if lower == "host" || lower == "content-length" || lower == "connection" {
                    continue;
                }
                hdr_pairs.push((k, v));
            }
        }
    }

    let mut upstream_res = None;
    for attempt in 0..2 {
        let mut req = state.http.request(req_method.clone(), target_url);
        for (k, v) in &hdr_pairs {
            req = req.header(k, v);
        }
        if !body.is_empty() {
            req = req.body(body.clone());
        }
        match req.send().await {
            Ok(r) => {
                upstream_res = Some(Ok(r));
                break;
            }
            Err(err) if attempt == 0 && (err.is_connect() || err.is_timeout()) => {
                tracing::warn!(url = %target_url, error = %err, "retrying yt_proxy after transient error");
                continue;
            }
            Err(err) => {
                upstream_res = Some(Err(err));
                break;
            }
        }
    }

    let upstream = match upstream_res.expect("upstream_res populated") {
        Ok(r) => r,
        Err(err) => {
            return with_cors_headers(
                (StatusCode::BAD_GATEWAY, format!("upstream failed: {err}")).into_response(),
            );
        }
    };

    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    tracing::info!(status = status.as_u16(), url = %target_url, "yt_proxy");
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

    let resp_bytes = match upstream.bytes().await {
        Ok(b) => b,
        Err(err) => {
            return with_cors_headers(
                (StatusCode::BAD_GATEWAY, format!("read failed: {err}")).into_response(),
            );
        }
    };

    let resp = builder
        .body(Body::from(resp_bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    with_cors_headers(resp)
}

async fn handle_stream(
    AxumPath(video_id): AxumPath<String>,
    headers: HeaderMap,
    State(state): State<ProxyState>,
) -> Response {
    if !is_safe_id(&video_id) {
        return with_cors_headers((StatusCode::BAD_REQUEST, "invalid video id").into_response());
    }

    if let Some((ext, bytes)) = state.ephemeral.read().await.get(&video_id).cloned() {
        return with_cors_headers(serve_ephemeral_bytes(&bytes, &ext, &headers));
    }

    if let Some(cached_path) = state.cache.find_cached(&video_id) {
        return with_cors_headers(serve_cached_file(&cached_path, &headers).await);
    }

    let target = state.targets.read().await.get(&video_id).cloned();
    let Some(target) = target else {
        return with_cors_headers((StatusCode::NOT_FOUND, "stream not registered").into_response());
    };

    let mut req = state.stream_http.get(&target.upstream_url);
    if let Some(range) = headers.get(header::RANGE) {
        req = req.header(header::RANGE, range);
    }

    let upstream = match req.send().await {
        Ok(r) => r,
        Err(err) => {
            tracing::warn!(video_id = %video_id, error = %err, "upstream stream fetch failed");
            return with_cors_headers(
                (StatusCode::BAD_GATEWAY, "upstream fetch failed").into_response(),
            );
        }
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
    with_cors_headers(resp)
}

fn content_type_for_ext(ext: Option<&str>) -> &'static str {
    match ext {
        Some("webm") => "audio/webm",
        Some("ogg") => "audio/ogg",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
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

    if file.seek(SeekFrom::Start(start)).await.is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, "seek failed").into_response();
    }

    let mut buf = vec![0u8; len as usize];
    if file.read_exact(&mut buf).await.is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, "read failed").into_response();
    }

    build_byte_response(
        Body::from(buf),
        total_len,
        start,
        end,
        partial,
        content_type,
    )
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
        assert!(!is_allowed_yt_proxy_url("https://evil.example.com/steal"));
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
