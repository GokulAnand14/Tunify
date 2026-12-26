use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use tauri::{AppHandle, Manager, WebviewWindow};
use tunify_core::{PlaybackState, PlaybackStatus};

enum MediaCommand {
    Sync(PlaybackState),
    Shutdown,
}

#[derive(PartialEq, Eq)]
struct MetadataKey {
    track_id: String,
    title: String,
    artist: String,
    album: Option<String>,
    cover_url: Option<String>,
    duration_secs: u64,
}

#[derive(Clone)]
pub struct MediaKeyBridge {
    tx: Sender<MediaCommand>,
    active: Arc<AtomicBool>,
    worker: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl MediaKeyBridge {
    pub fn spawn(
        window: &WebviewWindow,
        on_event: impl Fn(MediaControlEvent) + Send + Sync + 'static,
    ) -> Option<Self> {
        let hwnd_val: Option<usize> =
            window
                .window_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(w) => Some(w.hwnd.get() as usize),
                    _ => None,
                });

        let (tx, rx) = mpsc::channel::<MediaCommand>();
        let active = Arc::new(AtomicBool::new(true));
        let worker_active = active.clone();

        let handle = std::thread::Builder::new()
            .name("tunify-media-keys".to_string())
            .spawn(move || {
                let hwnd = hwnd_val.map(|addr| addr as *mut std::ffi::c_void);
                let config = PlatformConfig {
                    dbus_name: "tunify",
                    display_name: "Tunify",
                    hwnd,
                };
                let Ok(mut controls) = MediaControls::new(config) else {
                    tracing::warn!("failed to initialize OS media controls");
                    worker_active.store(false, Ordering::Release);
                    return;
                };
                if let Err(err) = controls.attach(move |ev| on_event(ev)) {
                    tracing::warn!("failed to attach OS media control handler: {err:?}");
                    worker_active.store(false, Ordering::Release);
                    return;
                }

                let mut last_metadata: Option<MetadataKey> = None;

                while let Ok(cmd) = rx.recv() {
                    let state = match cmd {
                        MediaCommand::Sync(s) => s,
                        MediaCommand::Shutdown => break,
                    };

                    if let Some(track) = &state.current_track {
                        let artist = track
                            .artists
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let album = track.album.as_ref().map(|a| a.title.clone());
                        let key = MetadataKey {
                            track_id: track.id.clone(),
                            title: track.title.clone(),
                            artist,
                            album,
                            cover_url: track.thumbnail_url.clone(),
                            duration_secs: track.duration_secs,
                        };
                        if last_metadata.as_ref() != Some(&key) {
                            let meta = MediaMetadata {
                                title: Some(&key.title),
                                artist: if key.artist.is_empty() {
                                    None
                                } else {
                                    Some(&key.artist)
                                },
                                album: key.album.as_deref(),
                                cover_url: key.cover_url.as_deref(),
                                duration: Some(Duration::from_secs(key.duration_secs)),
                            };
                            let _ = controls.set_metadata(meta);
                            last_metadata = Some(key);
                        }
                    } else {
                        last_metadata = None;
                    }

                    let progress = Some(MediaPosition(Duration::from_secs_f64(
                        state.position_secs.max(0.0),
                    )));
                    let playback = match state.status {
                        PlaybackStatus::Playing => MediaPlayback::Playing { progress },
                        PlaybackStatus::Paused | PlaybackStatus::Loading => {
                            MediaPlayback::Paused { progress }
                        }
                        PlaybackStatus::Stopped | PlaybackStatus::Error => MediaPlayback::Stopped,
                    };
                    let _ = controls.set_playback(playback);
                }

                worker_active.store(false, Ordering::Release);
                // `controls` is dropped here before returning so the HWND reference is released.
                drop(controls);
            })
            .ok()?;

        Some(Self {
            tx,
            active,
            worker: Arc::new(Mutex::new(Some(handle))),
        })
    }

    pub fn sync(&self, state: &PlaybackState) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        if self.tx.send(MediaCommand::Sync(state.clone())).is_err() {
            self.active.store(false, Ordering::Release);
        }
    }

    pub fn shutdown(&self) {
        self.active.store(false, Ordering::Release);
        let _ = self.tx.send(MediaCommand::Shutdown);
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

pub fn bind_window_media_keys(
    app: &AppHandle,
    on_event: impl Fn(MediaControlEvent) + Send + Sync + 'static,
) -> Option<MediaKeyBridge> {
    let win = app.get_webview_window("main")?;
    MediaKeyBridge::spawn(&win, on_event)
}
