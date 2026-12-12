use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use jni::JNIEnv;
use jni::JavaVM;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jdouble, jstring};
use serde::Serialize;
use tokio::sync::broadcast;
use tunify_audio::LocalProxyServer;
use tunify_backend::{
    AudioBackend, AudioLevelPayload, BackendSink, RpcServerHandle, SabrRequiredPayload,
    TunifyEngine, TunifyRpcServer,
};
use tunify_core::{PlaybackState, PlaybackStatus};

struct AndroidCallbackBridge {
    jvm: JavaVM,
    callback: Mutex<Option<GlobalRef>>,
}

impl AndroidCallbackBridge {
    fn new(jvm: JavaVM, callback: GlobalRef) -> Self {
        Self {
            jvm,
            callback: Mutex::new(Some(callback)),
        }
    }

    fn set_callback(&self, callback: GlobalRef) {
        *self.callback.lock().expect("callback mutex poisoned") = Some(callback);
    }

    fn call_json_method(&self, method: &str, sig: &str, json: &str) {
        let guard = self.callback.lock().expect("callback mutex poisoned");
        let Some(target) = guard.as_ref().cloned() else {
            return;
        };
        drop(guard);

        let Ok(mut env) = self.jvm.attach_current_thread() else {
            return;
        };
        let Ok(jmsg) = env.new_string(json) else {
            return;
        };
        let obj = JObject::from(jmsg);
        if let Err(err) = env.call_method(target.as_obj(), method, sig, &[JValue::Object(&obj)]) {
            tracing::warn!(method, error = %err, "JNI callback failed");
            let _ = env.exception_clear();
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioDirectiveJson<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    volume: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position_secs: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataPayloadJson {
    title: String,
    artist: String,
    album: String,
    artwork_url: Option<String>,
    status: PlaybackStatus,
    duration_secs: f64,
    position_secs: f64,
}

struct AndroidAudioBackend {
    bridge: Arc<AndroidCallbackBridge>,
    pos: Mutex<AndroidPosition>,
    proxy: Mutex<Option<LocalProxyServer>>,
    bg_req_seq: AtomicU64,
}

#[derive(Default)]
struct AndroidPosition {
    secs: f64,
    playing: bool,
    last_tick: Option<std::time::Instant>,
}

impl AndroidAudioBackend {
    fn new(bridge: Arc<AndroidCallbackBridge>) -> Self {
        Self {
            bridge,
            pos: Mutex::new(AndroidPosition::default()),
            proxy: Mutex::new(None),
            bg_req_seq: AtomicU64::new(0),
        }
    }

    fn set_proxy(&self, proxy: LocalProxyServer) {
        *self.proxy.lock().expect("android proxy mutex poisoned") = Some(proxy);
    }

    fn send_directive(&self, directive: AudioDirectiveJson<'_>) {
        if let Ok(json) = serde_json::to_string(&directive) {
            self.bridge
                .call_json_method("onAudioDirective", "(Ljava/lang/String;)V", &json);
        }
    }
}

impl AudioBackend for AndroidAudioBackend {
    fn load_cached(
        &self,
        _path: PathBuf,
        proxy_url: String,
        volume: f32,
        _loudness_db: Option<f32>,
    ) -> Result<Option<f64>, String> {
        self.load_stream(proxy_url, volume)
    }

    fn load_ephemeral(
        &self,
        _bytes: Vec<u8>,
        proxy_url: String,
        volume: f32,
        _loudness_db: Option<f32>,
    ) -> Result<Option<f64>, String> {
        self.load_stream(proxy_url, volume)
    }

    fn load_stream(&self, proxy_url: String, volume: f32) -> Result<Option<f64>, String> {
        {
            let mut st = self.pos.lock().expect("android pos mutex poisoned");
            st.secs = 0.0;
            st.playing = true;
            st.last_tick = Some(std::time::Instant::now());
        }
        self.send_directive(AudioDirectiveJson {
            action: "load",
            url: Some(&proxy_url),
            volume: Some(volume),
            position_secs: None,
        });
        Ok(None)
    }

    fn play(&self) {
        {
            let mut st = self.pos.lock().expect("android pos mutex poisoned");
            st.playing = true;
            st.last_tick = Some(std::time::Instant::now());
        }
        self.send_directive(AudioDirectiveJson {
            action: "play",
            url: None,
            volume: None,
            position_secs: None,
        });
    }

    fn pause(&self) {
        {
            let mut st = self.pos.lock().expect("android pos mutex poisoned");
            if st.playing {
                if let Some(last) = st.last_tick.take() {
                    st.secs += last.elapsed().as_secs_f64();
                }
                st.playing = false;
            }
        }
        self.send_directive(AudioDirectiveJson {
            action: "pause",
            url: None,
            volume: None,
            position_secs: None,
        });
    }

    fn stop(&self) {
        {
            let mut st = self.pos.lock().expect("android pos mutex poisoned");
            st.secs = 0.0;
            st.playing = false;
            st.last_tick = None;
        }
        self.send_directive(AudioDirectiveJson {
            action: "stop",
            url: None,
            volume: None,
            position_secs: None,
        });
    }

    fn seek(&self, position_secs: f64) {
        let clamped = position_secs.max(0.0);
        {
            let mut st = self.pos.lock().expect("android pos mutex poisoned");
            st.secs = clamped;
            if st.playing {
                st.last_tick = Some(std::time::Instant::now());
            }
        }
        self.send_directive(AudioDirectiveJson {
            action: "seek",
            url: None,
            volume: None,
            position_secs: Some(clamped),
        });
    }

    fn set_volume(&self, volume: f32) {
        self.send_directive(AudioDirectiveJson {
            action: "volume",
            url: None,
            volume: Some(volume.clamp(0.0, 1.0)),
            position_secs: None,
        });
    }

    fn position_secs(&self) -> f64 {
        let mut st = self.pos.lock().expect("android pos mutex poisoned");
        if st.playing {
            if let Some(last) = st.last_tick.take() {
                let now = std::time::Instant::now();
                st.secs += now.duration_since(last).as_secs_f64();
                st.last_tick = Some(now);
            }
        }
        st.secs
    }

    fn sync_external_position(&self, secs: f64) {
        let mut st = self.pos.lock().expect("android pos mutex poisoned");
        st.secs = secs.max(0.0);
        if st.playing {
            st.last_tick = Some(std::time::Instant::now());
        }
    }

    fn prefers_direct_streams(&self) -> bool {
        true
    }

    fn takes_ephemeral_bytes(&self) -> bool {
        false
    }

    fn mint_po_token<'a>(
        &'a self,
        video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let proxy = self
                .proxy
                .lock()
                .expect("android proxy mutex poisoned")
                .clone()
                .ok_or_else(|| "Proxy server unavailable".to_string())?;

            if proxy.wait_bg_ready(Duration::from_secs(18)).await.is_err() {
                proxy.reset_bg_ready();
                let reinit_json = serde_json::json!({ "action": "reinit" }).to_string();
                self.bridge.call_json_method(
                    "onBotGuardCommand",
                    "(Ljava/lang/String;)V",
                    &reinit_json,
                );
                proxy.wait_bg_ready(Duration::from_secs(18)).await?;
            }

            let seq = self.bg_req_seq.fetch_add(1, Ordering::Relaxed);
            let req_id = format!("po-{seq}");
            let rx = proxy.register_bg_mint(req_id.clone());

            let mint_json = serde_json::json!({
                "action": "mint",
                "reqId": req_id,
                "videoId": video_id,
            })
            .to_string();
            self.bridge
                .call_json_method("onBotGuardCommand", "(Ljava/lang/String;)V", &mint_json);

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

    fn extract_watch_sabr<'a>(
        &'a self,
        video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let seq = self.bg_req_seq.fetch_add(1, Ordering::Relaxed);
            let req_id = format!("watch-{seq}");
            let cmd_json = serde_json::json!({
                "action": "extract_watch",
                "reqId": req_id,
                "videoId": video_id,
            })
            .to_string();
            self.dispatch_bg_command(req_id, cmd_json, 25, "Watch SABR extraction")
                .await
        })
    }

    fn sabr_fetch<'a>(
        &'a self,
        payload_json: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let seq = self.bg_req_seq.fetch_add(1, Ordering::Relaxed);
            let req_id = format!("fetch-{seq}");
            let cmd_json = serde_json::json!({
                "action": "sabr_fetch",
                "reqId": req_id,
                "payloadJson": payload_json,
            })
            .to_string();
            self.dispatch_bg_command(req_id, cmd_json, 25, "SABR WebView fetch")
                .await
        })
    }
}

impl AndroidAudioBackend {
    async fn dispatch_bg_command(
        &self,
        req_id: String,
        cmd_json: String,
        timeout_secs: u64,
        label: &str,
    ) -> Result<String, String> {
        let proxy = self
            .proxy
            .lock()
            .expect("android proxy mutex poisoned")
            .clone()
            .ok_or_else(|| "Proxy server unavailable".to_string())?;

        let rx = proxy.register_bg_mint(req_id.clone());
        self.bridge
            .call_json_method("onBotGuardCommand", "(Ljava/lang/String;)V", &cmd_json);

        match tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => {
                proxy.drop_bg_mint(&req_id);
                Err(format!("{label} dropped response"))
            }
            Err(_) => {
                proxy.drop_bg_mint(&req_id);
                Err(format!("{label} timed out"))
            }
        }
    }
}

struct AndroidSink {
    bridge: Arc<AndroidCallbackBridge>,
    events_tx: broadcast::Sender<String>,
    last_meta_key: Mutex<String>,
}

impl AndroidSink {
    fn new(bridge: Arc<AndroidCallbackBridge>, events_tx: broadcast::Sender<String>) -> Self {
        Self {
            bridge,
            events_tx,
            last_meta_key: Mutex::new(String::new()),
        }
    }

    fn broadcast<T: Serialize>(&self, event: &str, payload: &T) {
        if let Ok(val) = serde_json::to_value(payload) {
            if let Ok(text) = serde_json::to_string(&tunify_backend::rpc::EventEnvelope {
                event: event.to_string(),
                payload: val,
            }) {
                let _ = self.events_tx.send(text);
            }
        }
    }
}

impl BackendSink for AndroidSink {
    fn emit_playback(&self, state: &PlaybackState) {
        self.broadcast(tunify_backend::engine::PLAYBACK_EVENT, state);

        let track_id = state
            .current_track
            .as_ref()
            .map(|t| t.id.as_str())
            .unwrap_or("");
        let status_key = format!("{track_id}:{:?}:{:.0}", state.status, state.duration_secs);
        let should_push_meta = {
            let mut guard = self.last_meta_key.lock().expect("meta key mutex");
            if *guard == status_key {
                false
            } else {
                *guard = status_key;
                true
            }
        };

        if should_push_meta {
            let (title, artist, album, artwork_url) = match &state.current_track {
                Some(t) => {
                    let artists = t
                        .artists
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    (
                        t.title.clone(),
                        if artists.is_empty() {
                            "Tunify".to_string()
                        } else {
                            artists
                        },
                        t.album
                            .as_ref()
                            .map(|a| a.title.clone())
                            .unwrap_or_else(|| "Tunify".to_string()),
                        t.thumbnail_url.clone(),
                    )
                }
                None => (
                    "Tunify".to_string(),
                    String::new(),
                    "Tunify".to_string(),
                    None,
                ),
            };
            if let Ok(json) = serde_json::to_string(&MetadataPayloadJson {
                title,
                artist,
                album,
                artwork_url,
                status: state.status,
                duration_secs: state.duration_secs,
                position_secs: state.position_secs,
            }) {
                self.bridge
                    .call_json_method("onPlaybackMetadata", "(Ljava/lang/String;)V", &json);
            }
        }
    }

    fn emit_sabr_required(&self, payload: &SabrRequiredPayload) {
        self.broadcast(tunify_backend::engine::SABR_REQUIRED_EVENT, payload);
    }

    fn emit_audio_level(&self, payload: &AudioLevelPayload) {
        self.broadcast(tunify_backend::engine::AUDIO_LEVEL_EVENT, payload);
    }
}

struct AndroidRuntime {
    tokio: tokio::runtime::Runtime,
    engine: Arc<TunifyEngine>,
    rpc: RpcServerHandle,
    bridge: Arc<AndroidCallbackBridge>,
}

static RUNTIME: OnceLock<Arc<AndroidRuntime>> = OnceLock::new();

fn read_jstring(env: &mut JNIEnv<'_>, s: JString<'_>) -> Result<String, String> {
    env.get_string(&s)
        .map(|js| js.into())
        .map_err(|e| format!("failed to read JNI string: {e}"))
}

fn spawn_reactive_meter(
    runtime: &tokio::runtime::Runtime,
    engine: Arc<TunifyEngine>,
    rpc: RpcServerHandle,
) {
    runtime.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(50));
        let mut phase = 0.0f32;
        let mut was_active = false;
        loop {
            interval.tick().await;
            let playing =
                engine.playback.lock().expect("pb mutex").status == PlaybackStatus::Playing;
            if playing {
                phase += 0.28;
                let wave = 0.5 + 0.5 * phase.sin();
                let sub = 0.5 + 0.5 * (phase * 1.85 + 0.8).sin();
                rpc.emit_audio_level(&AudioLevelPayload {
                    level: 0.24 + wave * 0.22,
                    bass: 0.22 + sub * 0.34,
                    peak: 0.28 + wave * 0.26,
                });
                was_active = true;
            } else if was_active {
                rpc.emit_audio_level(&AudioLevelPayload {
                    level: 0.0,
                    bass: 0.0,
                    peak: 0.0,
                });
                was_active = false;
            }
        }
    });
}

fn init_tracing() {
    #[cfg(target_os = "android")]
    {
        use std::ffi::CString;
        use std::io::Write;

        #[link(name = "log")]
        unsafe extern "C" {
            fn __android_log_write(
                prio: std::ffi::c_int,
                tag: *const std::ffi::c_char,
                text: *const std::ffi::c_char,
            ) -> std::ffi::c_int;
        }

        struct AndroidLogWriter {
            buf: Vec<u8>,
        }

        impl Write for AndroidLogWriter {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.buf.extend_from_slice(data);
                Ok(data.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                if !self.buf.is_empty() {
                    let msg = String::from_utf8_lossy(&self.buf);
                    let trimmed = msg.trim_end_matches(['\r', '\n']);
                    if !trimmed.is_empty() {
                        if let (Ok(tag), Ok(cmsg)) =
                            (CString::new("TunifyRust"), CString::new(trimmed))
                        {
                            // ANDROID_LOG_INFO = 4
                            unsafe {
                                __android_log_write(4, tag.as_ptr(), cmsg.as_ptr());
                            }
                        }
                    }
                    self.buf.clear();
                }
                Ok(())
            }
        }

        impl Drop for AndroidLogWriter {
            fn drop(&mut self) {
                let _ = self.flush();
            }
        }

        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_writer(|| AndroidLogWriter { buf: Vec::new() })
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                    "tunify_backend=info,tunify_audio=info,tunify_yt=info,tunify_android=info"
                        .into()
                }),
            )
            .try_init();
        return;
    }

    #[cfg(not(target_os = "android"))]
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                "tunify_backend=info,tunify_audio=info,tunify_yt=info,tunify_android=info".into()
            }),
        )
        .try_init();
}

fn init_or_get_runtime(
    env: &mut JNIEnv<'_>,
    data_dir: String,
    cache_dir: String,
    app_version: String,
    callback: JObject<'_>,
) -> Result<Arc<AndroidRuntime>, String> {
    let global_cb = env
        .new_global_ref(callback)
        .map_err(|e| format!("failed to retain JNI callback: {e}"))?;

    if let Some(existing) = RUNTIME.get() {
        existing.bridge.set_callback(global_cb);
        return Ok(Arc::clone(existing));
    }

    init_tracing();

    let jvm = env
        .get_java_vm()
        .map_err(|e| format!("failed to get JavaVM: {e}"))?;
    let bridge = Arc::new(AndroidCallbackBridge::new(jvm, global_cb));
    let events_tx = TunifyRpcServer::create_broadcaster();
    let audio_backend = Arc::new(AndroidAudioBackend::new(Arc::clone(&bridge)));
    let audio_for_proxy = Arc::clone(&audio_backend);
    let sink = Arc::new(AndroidSink::new(Arc::clone(&bridge), events_tx.clone()));

    let tokio = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to start Tokio runtime: {e}"))?;

    let (engine, rpc) = tokio.block_on(async move {
        let engine = TunifyEngine::initialize(
            &PathBuf::from(data_dir),
            &PathBuf::from(cache_dir),
            app_version,
            audio_backend,
            sink,
        )
        .await?;
        audio_for_proxy.set_proxy(engine.proxy.clone());
        let rpc = TunifyRpcServer::start_with_broadcaster(Arc::clone(&engine), events_tx).await?;
        Ok::<_, String>((engine, rpc))
    })?;

    spawn_reactive_meter(&tokio, Arc::clone(&engine), rpc.clone());

    let rt = Arc::new(AndroidRuntime {
        tokio,
        engine,
        rpc,
        bridge,
    });

    if RUNTIME.set(Arc::clone(&rt)).is_err() {
        return Ok(Arc::clone(RUNTIME.get().expect("runtime initialized")));
    }
    Ok(rt)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeStartEngine<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    data_dir: JString<'local>,
    cache_dir: JString<'local>,
    app_version: JString<'local>,
    callback: JObject<'local>,
) -> jstring {
    let result = (|| -> Result<String, String> {
        let data_dir = read_jstring(&mut env, data_dir)?;
        let cache_dir = read_jstring(&mut env, cache_dir)?;
        let app_version = read_jstring(&mut env, app_version)?;
        let rt = init_or_get_runtime(&mut env, data_dir, cache_dir, app_version, callback)?;
        let payload = serde_json::json!({
            "rpcUrl": rt.rpc.base_url(),
            "proxyUrl": rt.engine.get_proxy_base_url(),
            "token": rt.rpc.token,
        });
        Ok(payload.to_string())
    })();

    match result {
        Ok(json) => env
            .new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Err(err) => {
            let _ = env.throw_new("java/lang/RuntimeException", err);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeMediaAction<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    action: JString<'local>,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let Ok(act) = read_jstring(&mut env, action) else {
        return;
    };
    let engine = Arc::clone(&rt.engine);
    rt.tokio.spawn(async move {
        engine.handle_media_action(&act).await;
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeSeekTo<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    position_secs: jdouble,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let engine = Arc::clone(&rt.engine);
    rt.tokio.spawn(async move {
        let _ = engine.seek_to(position_secs).await;
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeSyncPlayback<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    position_secs: jdouble,
    duration_secs: jdouble,
    is_playing: jboolean,
    play_when_ready: jboolean,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let pos = if position_secs.is_finite() && position_secs >= 0.0 {
        Some(position_secs)
    } else {
        None
    };
    let dur = if duration_secs.is_finite() && duration_secs > 0.0 {
        Some(duration_secs)
    } else {
        None
    };
    let engine = Arc::clone(&rt.engine);
    let playing = is_playing != 0;
    let wants_play = play_when_ready != 0;
    rt.tokio.spawn(async move {
        let _ = engine.mobile_sync_audio(pos, dur, Some(false)).await;
        let mut pb = engine.playback.lock().expect("pb mutex");
        let target = if playing {
            PlaybackStatus::Playing
        } else if !wants_play && pb.status == PlaybackStatus::Playing {
            PlaybackStatus::Paused
        } else {
            pb.status
        };
        if pb.status != target
            && (pb.status == PlaybackStatus::Playing
                || pb.status == PlaybackStatus::Paused
                || pb.status == PlaybackStatus::Loading)
        {
            pb.status = target;
            drop(pb);
            engine.emit_playback();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativePlaybackError<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    message: JString<'local>,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let Ok(msg) = read_jstring(&mut env, message) else {
        return;
    };
    rt.engine.set_playback_error(msg);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeBgReady<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    ok: jboolean,
    error: JString<'local>,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    if ok != 0 {
        tracing::info!("Android BotGuard worker reported ready");
        rt.engine.proxy.set_bg_ready(Ok(()));
    } else {
        let msg = if error.is_null() {
            "BotGuard initialization failed".to_string()
        } else {
            read_jstring(&mut env, error)
                .unwrap_or_else(|_| "BotGuard initialization failed".to_string())
        };
        tracing::warn!(error = %msg, "Android BotGuard worker init error");
        rt.engine.proxy.set_bg_ready(Err(msg));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeBgMinted<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    req_id: JString<'local>,
    ok: jboolean,
    token: JString<'local>,
    error: JString<'local>,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let Ok(id) = read_jstring(&mut env, req_id) else {
        return;
    };
    if ok != 0 {
        let tok = if token.is_null() {
            String::new()
        } else {
            read_jstring(&mut env, token).unwrap_or_default()
        };
        if tok.is_empty() {
            rt.engine
                .proxy
                .complete_bg_mint(&id, Err("Missing minted WebPO token".to_string()));
        } else {
            rt.engine.proxy.complete_bg_mint(&id, Ok(tok));
        }
    } else {
        let msg = if error.is_null() {
            "WebPO mint failed".to_string()
        } else {
            read_jstring(&mut env, error).unwrap_or_else(|_| "WebPO mint failed".to_string())
        };
        rt.engine.proxy.complete_bg_mint(&id, Err(msg));
    }
}

fn handle_bg_payload_callback<'local>(
    env: &mut JNIEnv<'local>,
    req_id: JString<'local>,
    ok: jboolean,
    payload: JString<'local>,
    error: JString<'local>,
    label: &str,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let Ok(id) = read_jstring(env, req_id) else {
        return;
    };
    if ok != 0 {
        let data = if payload.is_null() {
            String::new()
        } else {
            read_jstring(env, payload).unwrap_or_default()
        };
        if data.is_empty() {
            rt.engine
                .proxy
                .complete_bg_mint(&id, Err(format!("Empty {label} payload")));
        } else {
            rt.engine.proxy.complete_bg_mint(&id, Ok(data));
        }
    } else {
        let msg = if error.is_null() {
            format!("{label} failed")
        } else {
            read_jstring(env, error).unwrap_or_else(|_| format!("{label} failed"))
        };
        rt.engine.proxy.complete_bg_mint(&id, Err(msg));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeWatchSabr<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    req_id: JString<'local>,
    ok: jboolean,
    payload: JString<'local>,
    error: JString<'local>,
) {
    handle_bg_payload_callback(
        &mut env,
        req_id,
        ok,
        payload,
        error,
        "watch SABR extraction",
    );
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_tunify_app_TunifyNative_nativeSabrFetch<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    req_id: JString<'local>,
    ok: jboolean,
    payload: JString<'local>,
    error: JString<'local>,
) {
    handle_bg_payload_callback(&mut env, req_id, ok, payload, error, "SABR WebView fetch");
}
