#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod desktop {
    use std::sync::mpsc::{self, Sender};
    use std::time::Duration;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig,
    };
    use tauri::{AppHandle, Manager, WebviewWindow};
    use tunify_core::{PlaybackState, PlaybackStatus};

    #[derive(Clone)]
    pub struct MediaKeyBridge {
        tx: Sender<PlaybackState>,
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

            let (tx, rx) = mpsc::channel::<PlaybackState>();

            std::thread::Builder::new()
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
                        return;
                    };
                    if let Err(err) = controls.attach(move |ev| on_event(ev)) {
                        tracing::warn!("failed to attach OS media control handler: {err:?}");
                        return;
                    }

                    while let Ok(state) = rx.recv() {
                        if let Some(track) = &state.current_track {
                            let artist = track
                                .artists
                                .iter()
                                .map(|a| a.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let album = track.album.as_ref().map(|a| a.title.as_str());
                            let meta = MediaMetadata {
                                title: Some(&track.title),
                                artist: if artist.is_empty() {
                                    None
                                } else {
                                    Some(&artist)
                                },
                                album,
                                cover_url: track.thumbnail_url.as_deref(),
                                duration: Some(Duration::from_secs(track.duration_secs)),
                            };
                            let _ = controls.set_metadata(meta);
                        }

                        let progress = Some(MediaPosition(Duration::from_secs_f64(
                            state.position_secs.max(0.0),
                        )));
                        let playback = match state.status {
                            PlaybackStatus::Playing => MediaPlayback::Playing { progress },
                            PlaybackStatus::Paused | PlaybackStatus::Loading => {
                                MediaPlayback::Paused { progress }
                            }
                            PlaybackStatus::Stopped | PlaybackStatus::Error => {
                                MediaPlayback::Stopped
                            }
                        };
                        let _ = controls.set_playback(playback);
                    }
                })
                .ok()?;

            Some(Self { tx })
        }

        pub fn sync(&self, state: &PlaybackState) {
            let _ = self.tx.send(state.clone());
        }
    }

    pub fn bind_window_media_keys(
        app: &AppHandle,
        on_event: impl Fn(MediaControlEvent) + Send + Sync + 'static,
    ) -> Option<MediaKeyBridge> {
        let win = app.get_webview_window("main")?;
        MediaKeyBridge::spawn(&win, on_event)
    }
}
