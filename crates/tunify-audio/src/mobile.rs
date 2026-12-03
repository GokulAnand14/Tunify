use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum MobilePlayerDirective {
    LoadUrl { url: String, volume: f32 },
    Play,
    Pause,
    Stop,
    Seek(f64),
    SetVolume(f32),
}

#[derive(Default)]
struct MobilePosition {
    secs: f64,
    playing: bool,
    last_tick: Option<Instant>,
}

#[derive(Clone)]
pub struct MobilePlayer {
    pos: Arc<Mutex<MobilePosition>>,
    on_directive: Arc<dyn Fn(MobilePlayerDirective) + Send + Sync>,
}

impl MobilePlayer {
    pub fn new(on_directive: impl Fn(MobilePlayerDirective) + Send + Sync + 'static) -> Self {
        Self {
            pos: Arc::new(Mutex::new(MobilePosition::default())),
            on_directive: Arc::new(on_directive),
        }
    }

    pub fn load_url(&self, url: String, volume: f32) {
        {
            let mut st = self.pos.lock().expect("mobile position mutex poisoned");
            st.secs = 0.0;
            st.playing = true;
            st.last_tick = Some(Instant::now());
        }
        (self.on_directive)(MobilePlayerDirective::LoadUrl { url, volume });
    }

    pub fn play(&self) {
        {
            let mut st = self.pos.lock().expect("mobile position mutex poisoned");
            st.playing = true;
            st.last_tick = Some(Instant::now());
        }
        (self.on_directive)(MobilePlayerDirective::Play);
    }

    pub fn pause(&self) {
        {
            let mut st = self.pos.lock().expect("mobile position mutex poisoned");
            if st.playing {
                if let Some(last) = st.last_tick.take() {
                    st.secs += last.elapsed().as_secs_f64();
                }
                st.playing = false;
            }
        }
        (self.on_directive)(MobilePlayerDirective::Pause);
    }

    pub fn stop(&self) {
        {
            let mut st = self.pos.lock().expect("mobile position mutex poisoned");
            st.secs = 0.0;
            st.playing = false;
            st.last_tick = None;
        }
        (self.on_directive)(MobilePlayerDirective::Stop);
    }

    pub fn seek(&self, secs: f64) {
        {
            let mut st = self.pos.lock().expect("mobile position mutex poisoned");
            st.secs = secs.max(0.0);
            if st.playing {
                st.last_tick = Some(Instant::now());
            }
        }
        (self.on_directive)(MobilePlayerDirective::Seek(secs.max(0.0)));
    }

    pub fn set_volume(&self, volume: f32) {
        (self.on_directive)(MobilePlayerDirective::SetVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn position_secs(&self) -> f64 {
        let mut st = self.pos.lock().expect("mobile position mutex poisoned");
        if st.playing {
            if let Some(last) = st.last_tick.take() {
                let now = Instant::now();
                st.secs += now.duration_since(last).as_secs_f64();
                st.last_tick = Some(now);
            }
        }
        st.secs
    }

    pub fn sync_external_position(&self, secs: f64) {
        let mut st = self.pos.lock().expect("mobile position mutex poisoned");
        st.secs = secs.max(0.0);
        if st.playing {
            st.last_tick = Some(Instant::now());
        }
    }
}
