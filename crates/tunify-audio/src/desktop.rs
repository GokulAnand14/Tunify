use std::fs::File;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::source::SeekError;
use rodio::{
    ChannelCount, Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Sample, SampleRate, Source,
};
use thiserror::Error;
use tunify_core::EqSettings;

use crate::dsp::{
    EqProcessor, FFT_SIZE, Limiter, SPECTRUM_BANDS, SharedEq, SpectrumAnalyser, shared_eq,
};

#[derive(Debug, Error)]
pub enum DesktopAudioError {
    #[error("failed to open audio output device: {0}")]
    DeviceOpen(String),

    #[error("failed to open audio file: {0}")]
    FileOpen(#[from] std::io::Error),

    #[error("audio decode error: {0}")]
    Decode(String),
}

pub type Result<T> = std::result::Result<T, DesktopAudioError>;

#[derive(Debug, Clone)]
pub enum EngineEvent {
    TrackEnded,
    Error(String),
}

enum AudioInput {
    File(PathBuf),
    Memory(Vec<u8>),
}

enum Command {
    Load {
        input: AudioInput,
        volume: f32,
        loudness_db: Option<f32>,
        reply: Sender<Result<Option<f64>>>,
    },
    Play,
    Pause,
    Stop,
    Seek(f64),
    SetVolume(f32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioLevel {
    pub level: f32,
    pub bass: f32,
    pub peak: f32,
    pub bands: [f32; SPECTRUM_BANDS],
}

#[derive(Default)]
struct AudioMeterState {
    level_bits: AtomicU32,
    bass_bits: AtomicU32,
    peak_bits: AtomicU32,
    band_bits: [AtomicU32; SPECTRUM_BANDS],
    active: AtomicBool,
    muted: AtomicBool,
    effective_vol_bits: AtomicU32,
}

impl AudioMeterState {
    fn store(&self, level: f32, bass: f32, peak: f32, bands: &[f32; SPECTRUM_BANDS]) {
        self.level_bits.store(level.to_bits(), Ordering::Relaxed);
        self.bass_bits.store(bass.to_bits(), Ordering::Relaxed);
        self.peak_bits.store(peak.to_bits(), Ordering::Relaxed);
        for (slot, val) in self.band_bits.iter().zip(bands.iter()) {
            slot.store(val.to_bits(), Ordering::Relaxed);
        }
    }

    fn set_effective_vol(&self, vol: f32) {
        self.effective_vol_bits
            .store(vol.to_bits(), Ordering::Relaxed);
    }

    fn effective_vol(&self) -> f64 {
        let v = f32::from_bits(self.effective_vol_bits.load(Ordering::Relaxed));
        if v.is_finite() && v > 0.0 {
            f64::from(v)
        } else {
            1.0
        }
    }

    fn reset(&self) {
        self.store(0.0, 0.0, 0.0, &[0.0; SPECTRUM_BANDS]);
    }

    fn snapshot(&self) -> AudioLevel {
        if !self.active.load(Ordering::Relaxed) || self.muted.load(Ordering::Relaxed) {
            return AudioLevel::default();
        }
        let mut bands = [0.0f32; SPECTRUM_BANDS];
        for (slot, atom) in bands.iter_mut().zip(self.band_bits.iter()) {
            *slot = f32::from_bits(atom.load(Ordering::Relaxed));
        }
        AudioLevel {
            level: f32::from_bits(self.level_bits.load(Ordering::Relaxed)),
            bass: f32::from_bits(self.bass_bits.load(Ordering::Relaxed)),
            peak: f32::from_bits(self.peak_bits.load(Ordering::Relaxed)),
            bands,
        }
    }
}

/// Transparent `rodio::Source` processor combining:
/// 1. 10-band coupled EQ + preamp + balance/mono
/// 2. 512-sample Hann-windowed FFT spectrum + RMS/bass/peak metering
/// 3. Smooth 35 ms start/seek fade-in ramp to eliminate clicks
/// 4. 8 ms look-ahead soft-knee limiter preventing EQ boost clipping
struct AudioMeterSource<S> {
    inner: S,
    meter: Arc<AudioMeterState>,
    channels: usize,
    sample_rate: u32,
    lp_alpha: f32,
    lp_state: f32,
    eq: EqProcessor,
    limiter: Limiter,
    spectrum: SpectrumAnalyser,
    fft_buf: [f32; FFT_SIZE],
    fft_cursor: usize,
    frame_in: Vec<f64>,
    frame_out: Vec<f32>,
    out_cursor: usize,
    sum_sq: f32,
    bass_sum_sq: f32,
    frame_count: usize,
    smooth_level: f32,
    smooth_bass: f32,
    smooth_peak: f32,
    fade_pos: usize,
    fade_len: usize,
}

impl<S: Source> AudioMeterSource<S> {
    const WINDOW_FRAMES: usize = 512;
    const BASS_CUTOFF_HZ: f32 = 140.0;
    const FADE_MS: f64 = 35.0;

    fn new(
        inner: S,
        meter: Arc<AudioMeterState>,
        shared_eq: SharedEq,
        eq_version: Arc<AtomicU64>,
    ) -> Self {
        let channels = usize::from(inner.channels().get()).max(1);
        let sample_rate = inner.sample_rate().get().max(1);
        let sr_f = sample_rate as f32;
        let dt = 1.0 / sr_f;
        let rc = 1.0 / (2.0 * std::f32::consts::PI * Self::BASS_CUTOFF_HZ);
        let lp_alpha = dt / (rc + dt);
        let fade_len = ((Self::FADE_MS / 1000.0 * f64::from(sample_rate)).round() as usize).max(1);

        Self {
            inner,
            meter,
            channels,
            sample_rate,
            lp_alpha,
            lp_state: 0.0,
            eq: EqProcessor::new(shared_eq, sample_rate, channels).with_version(eq_version),
            limiter: Limiter::new(f64::from(sample_rate)),
            spectrum: SpectrumAnalyser::new(FFT_SIZE),
            fft_buf: [0.0; FFT_SIZE],
            fft_cursor: 0,
            frame_in: vec![0.0; channels],
            frame_out: vec![0.0; channels],
            out_cursor: channels,
            sum_sq: 0.0,
            bass_sum_sq: 0.0,
            frame_count: 0,
            smooth_level: 0.0,
            smooth_bass: 0.0,
            smooth_peak: 0.0,
            fade_pos: 0,
            fade_len,
        }
    }

    fn reset_fade(&mut self) {
        self.fade_pos = 0;
    }

    fn update_meter_window(&mut self) {
        let inv = 1.0 / Self::WINDOW_FRAMES as f32;
        let rms = (self.sum_sq * inv).sqrt();
        let bass_rms = (self.bass_sum_sq * inv).sqrt();

        let norm_level = (rms * 3.0).clamp(0.0, 1.0).powf(0.78);
        let norm_bass = (bass_rms * 3.8).clamp(0.0, 1.0).powf(0.75);

        let level_coeff = if norm_level > self.smooth_level {
            0.45
        } else {
            0.16
        };
        let bass_coeff = if norm_bass > self.smooth_bass {
            0.52
        } else {
            0.20
        };

        let prev_bass = self.smooth_bass;
        self.smooth_level += (norm_level - self.smooth_level) * level_coeff;
        self.smooth_bass += (norm_bass - self.smooth_bass) * bass_coeff;

        let transient = ((norm_bass - prev_bass) * 2.8).clamp(0.0, 1.0);
        self.smooth_peak = (self.smooth_peak * 0.78).max(transient);

        let bands = self.spectrum.compute_bands(&self.fft_buf);
        self.meter.store(
            self.smooth_level,
            self.smooth_bass,
            self.smooth_peak,
            &bands,
        );

        self.sum_sq = 0.0;
        self.bass_sum_sq = 0.0;
        self.frame_count = 0;
        self.fft_cursor = 0;
    }

    fn refill_frame(&mut self) -> bool {
        for slot in &mut self.frame_in {
            let Some(sample) = self.inner.next() else {
                return false;
            };
            *slot = if sample.is_finite() {
                f64::from(sample)
            } else {
                0.0
            };
        }

        self.eq.process_frame(&mut self.frame_in);

        let mono = (self.frame_in.iter().sum::<f64>() / self.channels as f64) as f32;
        self.lp_state += self.lp_alpha * (mono - self.lp_state);
        self.sum_sq += mono * mono;
        self.bass_sum_sq += self.lp_state * self.lp_state;
        if self.fft_cursor < FFT_SIZE {
            self.fft_buf[self.fft_cursor] = mono;
            self.fft_cursor += 1;
        }
        self.frame_count += 1;
        if self.frame_count >= Self::WINDOW_FRAMES {
            self.eq.sync();
            self.update_meter_window();
        }

        let fade = if self.fade_pos < self.fade_len {
            let t = self.fade_pos as f64 / self.fade_len as f64;
            self.fade_pos += 1;
            t * t * (3.0 - 2.0 * t)
        } else {
            1.0
        };

        let eff_vol = self.meter.effective_vol();
        let full_scale = if eff_vol > 1e-4 { 1.0 / eff_vol } else { 1.0 };

        if self.channels >= 2 {
            let limited = self.limiter.process_stereo_frame(
                self.frame_in[0] * fade,
                self.frame_in[1] * fade,
                full_scale,
            );
            self.frame_out[0] = limited[0] as f32;
            self.frame_out[1] = limited[1] as f32;
            for ch in 2..self.channels {
                self.frame_out[ch] =
                    (self.frame_in[ch] * fade).clamp(-full_scale, full_scale) as f32;
            }
        } else {
            let limited = self.limiter.process_stereo_frame(
                self.frame_in[0] * fade,
                self.frame_in[0] * fade,
                full_scale,
            );
            self.frame_out[0] = limited[0] as f32;
        }

        self.out_cursor = 0;
        true
    }
}

impl<S: Source> Iterator for AudioMeterSource<S> {
    type Item = Sample;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.out_cursor >= self.channels && !self.refill_frame() {
            return None;
        }
        let sample = self.frame_out[self.out_cursor];
        self.out_cursor += 1;
        Some(sample)
    }
}

impl<S: Source> Source for AudioMeterSource<S> {
    #[inline]
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    #[inline]
    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }

    #[inline]
    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    #[inline]
    fn try_seek(&mut self, pos: Duration) -> std::result::Result<(), SeekError> {
        let res = self.inner.try_seek(pos);
        if res.is_ok() {
            self.lp_state = 0.0;
            self.sum_sq = 0.0;
            self.bass_sum_sq = 0.0;
            self.frame_count = 0;
            self.fft_cursor = 0;
            self.out_cursor = self.channels;
            self.eq.reset();
            self.limiter.reset();
            self.spectrum.reset();
            self.reset_fade();
            let _ = self.sample_rate;
        }
        res
    }
}

#[derive(Default)]
struct SharedPosition {
    secs: f64,
    playing: bool,
    last_tick: Option<Instant>,
    loudness_gain: f32,
    user_volume: f32,
}

#[derive(Clone)]
pub struct DesktopPlayer {
    tx: Sender<Command>,
    pos: Arc<Mutex<SharedPosition>>,
    meter: Arc<AudioMeterState>,
    eq: SharedEq,
    eq_version: Arc<AtomicU64>,
}

impl DesktopPlayer {
    pub fn spawn(on_event: impl Fn(EngineEvent) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<Command>();
        let pos = Arc::new(Mutex::new(SharedPosition {
            secs: 0.0,
            playing: false,
            last_tick: None,
            loudness_gain: 1.0,
            user_volume: 0.85,
        }));
        let meter = Arc::new(AudioMeterState::default());
        meter.set_effective_vol(0.85);
        let eq = shared_eq();
        let eq_version = Arc::new(AtomicU64::new(0));
        let pos_thread = pos.clone();
        let meter_thread = meter.clone();
        let eq_thread = eq.clone();
        let eq_ver_thread = eq_version.clone();

        std::thread::Builder::new()
            .name("tunify-audio-engine".to_string())
            .spawn(move || {
                audio_thread_loop(
                    rx,
                    pos_thread,
                    meter_thread,
                    eq_thread,
                    eq_ver_thread,
                    on_event,
                );
            })
            .expect("failed to spawn audio thread");

        Self {
            tx,
            pos,
            meter,
            eq,
            eq_version,
        }
    }

    pub fn set_eq(&self, next: EqSettings) {
        let mut guard = self.eq.lock().unwrap_or_else(|e| e.into_inner());
        *guard = next.clamped();
        self.eq_version.fetch_add(1, Ordering::Release);
    }

    pub fn load_and_play(
        &self,
        path: PathBuf,
        volume: f32,
        loudness_db: Option<f32>,
    ) -> Result<Option<f64>> {
        self.load_input(AudioInput::File(path), volume, loudness_db)
    }

    pub fn load_and_play_bytes(
        &self,
        bytes: Vec<u8>,
        volume: f32,
        loudness_db: Option<f32>,
    ) -> Result<Option<f64>> {
        self.load_input(AudioInput::Memory(bytes), volume, loudness_db)
    }

    fn load_input(
        &self,
        input: AudioInput,
        volume: f32,
        loudness_db: Option<f32>,
    ) -> Result<Option<f64>> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(Command::Load {
                input,
                volume,
                loudness_db,
                reply: reply_tx,
            })
            .map_err(|_| DesktopAudioError::DeviceOpen("audio thread terminated".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| DesktopAudioError::DeviceOpen("audio thread dropped reply".to_string()))?
    }

    pub fn play(&self) {
        let _ = self.tx.send(Command::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Command::Pause);
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Command::Stop);
    }

    pub fn seek(&self, secs: f64) {
        let _ = self.tx.send(Command::Seek(secs.max(0.0)));
    }

    pub fn set_volume(&self, volume: f32) {
        let _ = self.tx.send(Command::SetVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn position_secs(&self) -> f64 {
        let mut p = self.pos.lock().unwrap_or_else(|e| e.into_inner());
        if p.playing {
            if let Some(last) = p.last_tick {
                let now = Instant::now();
                p.secs += now.duration_since(last).as_secs_f64();
                p.last_tick = Some(now);
            }
        }
        p.secs
    }

    pub fn audio_level(&self) -> AudioLevel {
        self.meter.snapshot()
    }

    pub fn is_playing(&self) -> bool {
        self.meter.active.load(Ordering::Relaxed)
    }
}

pub fn loudness_gain_factor(loudness_db: Option<f32>) -> f32 {
    match loudness_db {
        Some(db) if db.is_finite() => 10f32.powf(-db / 20.0).clamp(0.25, 1.35),
        _ => 1.0,
    }
}

fn append_decoded<S>(
    p: &Player,
    decoder: S,
    volume: f32,
    loudness_db: Option<f32>,
    pos: &Arc<Mutex<SharedPosition>>,
    meter: &Arc<AudioMeterState>,
    shared_eq: &SharedEq,
    eq_version: &Arc<AtomicU64>,
) -> Option<f64>
where
    S: Source<Item = Sample> + Send + 'static,
{
    let decoded_secs = decoder.total_duration().map(|d| d.as_secs_f64());
    let gain = loudness_gain_factor(loudness_db);
    let clamped_vol = volume.clamp(0.0, 1.0);
    let effective_vol = (clamped_vol * gain).clamp(0.0, 1.5);
    meter.set_effective_vol(effective_vol);
    p.set_volume(effective_vol);
    p.append(AudioMeterSource::new(
        decoder,
        meter.clone(),
        shared_eq.clone(),
        eq_version.clone(),
    ));
    p.play();
    meter.muted.store(clamped_vol <= 0.001, Ordering::Relaxed);
    meter.active.store(true, Ordering::Relaxed);
    {
        let mut st = pos.lock().unwrap_or_else(|e| e.into_inner());
        st.secs = 0.0;
        st.playing = true;
        st.last_tick = Some(Instant::now());
        st.loudness_gain = gain;
        st.user_volume = clamped_vol;
    }
    decoded_secs
}

fn audio_thread_loop(
    rx: mpsc::Receiver<Command>,
    pos: Arc<Mutex<SharedPosition>>,
    meter: Arc<AudioMeterState>,
    shared_eq: SharedEq,
    eq_version: Arc<AtomicU64>,
    on_event: impl Fn(EngineEvent) + Send + 'static,
) {
    let mut device_sink: Option<MixerDeviceSink> = None;
    let mut player: Option<Player> = None;
    let mut active_playback = false;

    loop {
        // Zero-CPU idle when nothing is playing (Spotifast pattern): block on recv until active.
        let msg = if active_playback {
            match rx.recv_timeout(Duration::from_millis(120)) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            }
        };

        match msg {
            Some(cmd) => match cmd {
                Command::Load {
                    input,
                    volume,
                    loudness_db,
                    reply,
                } => {
                    if device_sink.is_none() {
                        match DeviceSinkBuilder::open_default_sink() {
                            Ok(mut sink) => {
                                sink.log_on_drop(false);
                                player = Some(Player::connect_new(sink.mixer()));
                                device_sink = Some(sink);
                            }
                            Err(err) => {
                                let _ =
                                    reply.send(Err(DesktopAudioError::DeviceOpen(err.to_string())));
                                continue;
                            }
                        }
                    }

                    let Some(p) = player.as_ref() else {
                        let _ = reply.send(Err(DesktopAudioError::DeviceOpen(
                            "missing audio player".to_string(),
                        )));
                        continue;
                    };

                    p.clear();
                    meter.reset();
                    let result = (|| -> Result<Option<f64>> {
                        let decoded_secs = match input {
                            AudioInput::File(path) => {
                                let file = File::open(&path)?;
                                let decoder = Decoder::try_from(file)
                                    .map_err(|e| DesktopAudioError::Decode(e.to_string()))?;
                                append_decoded(
                                    p,
                                    decoder,
                                    volume,
                                    loudness_db,
                                    &pos,
                                    &meter,
                                    &shared_eq,
                                    &eq_version,
                                )
                            }
                            AudioInput::Memory(bytes) => {
                                let cursor = Cursor::new(bytes);
                                let decoder = Decoder::try_from(cursor)
                                    .map_err(|e| DesktopAudioError::Decode(e.to_string()))?;
                                append_decoded(
                                    p,
                                    decoder,
                                    volume,
                                    loudness_db,
                                    &pos,
                                    &meter,
                                    &shared_eq,
                                    &eq_version,
                                )
                            }
                        };
                        active_playback = true;
                        Ok(decoded_secs)
                    })();

                    if result.is_err() {
                        active_playback = false;
                        meter.active.store(false, Ordering::Relaxed);
                        meter.reset();
                    }
                    let _ = reply.send(result);
                }
                Command::Play => {
                    if let Some(p) = player.as_ref() {
                        p.play();
                        active_playback = !p.empty();
                        meter.active.store(active_playback, Ordering::Relaxed);
                        let mut st = pos.lock().unwrap_or_else(|e| e.into_inner());
                        st.playing = true;
                        st.last_tick = Some(Instant::now());
                    }
                }
                Command::Pause => {
                    if let Some(p) = player.as_ref() {
                        p.pause();
                        active_playback = false;
                        meter.active.store(false, Ordering::Relaxed);
                        meter.reset();
                        let mut st = pos.lock().unwrap_or_else(|e| e.into_inner());
                        if st.playing {
                            if let Some(last) = st.last_tick.take() {
                                st.secs += last.elapsed().as_secs_f64();
                            }
                            st.playing = false;
                        }
                    }
                }
                Command::Stop => {
                    active_playback = false;
                    meter.active.store(false, Ordering::Relaxed);
                    meter.reset();
                    if let Some(p) = player.as_ref() {
                        p.clear();
                    }
                    let mut st = pos.lock().unwrap_or_else(|e| e.into_inner());
                    st.secs = 0.0;
                    st.playing = false;
                    st.last_tick = None;
                }
                Command::Seek(secs) => {
                    if let Some(p) = player.as_ref() {
                        match p.try_seek(Duration::from_secs_f64(secs)) {
                            Ok(()) => {
                                let mut st = pos.lock().unwrap_or_else(|e| e.into_inner());
                                st.secs = secs;
                                if st.playing {
                                    st.last_tick = Some(Instant::now());
                                }
                            }
                            Err(err) => {
                                tracing::warn!(secs, error = %err, "desktop audio seek failed");
                            }
                        }
                    }
                }
                Command::SetVolume(vol) => {
                    let mut st = pos.lock().unwrap_or_else(|e| e.into_inner());
                    st.user_volume = vol.clamp(0.0, 1.0);
                    meter
                        .muted
                        .store(st.user_volume <= 0.001, Ordering::Relaxed);
                    let effective = (st.user_volume * st.loudness_gain).clamp(0.0, 1.5);
                    meter.set_effective_vol(effective);
                    if let Some(p) = player.as_ref() {
                        p.set_volume(effective);
                    }
                }
            },
            None => {
                if active_playback {
                    if let Some(p) = player.as_ref() {
                        if p.empty() {
                            active_playback = false;
                            meter.active.store(false, Ordering::Relaxed);
                            meter.reset();
                            {
                                let mut st = pos.lock().unwrap_or_else(|e| e.into_inner());
                                st.playing = false;
                                st.last_tick = None;
                            }
                            on_event(EngineEvent::TrackEnded);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    #[test]
    fn loudness_gain_clamps_safely() {
        assert!((loudness_gain_factor(None) - 1.0).abs() < 1e-6);
        assert!(loudness_gain_factor(Some(20.0)) >= 0.25);
        assert!(loudness_gain_factor(Some(-20.0)) <= 1.35);
    }

    #[test]
    fn meter_reports_zero_when_inactive_and_tracks_bass_vs_treble() {
        let meter = Arc::new(AudioMeterState::default());
        meter.set_effective_vol(1.0);
        meter.active.store(true, Ordering::Relaxed);
        let eq = shared_eq();
        let eq_ver = Arc::new(AtomicU64::new(0));

        let sr = 44_100u32;
        let bass_samples: Vec<f32> = (0..1024)
            .map(|i| (2.0 * std::f32::consts::PI * 60.0 * (i as f32 / sr as f32)).sin() * 0.5)
            .collect();
        let src = SamplesBuffer::new(
            NonZero::new(1).unwrap(),
            NonZero::new(sr).unwrap(),
            bass_samples,
        );
        let mut metered = AudioMeterSource::new(src, meter.clone(), eq.clone(), eq_ver.clone());
        for _ in metered.by_ref() {}
        let bass_lvl = meter.snapshot();
        assert!(
            bass_lvl.level > 0.2,
            "expected non-trivial RMS level, got {bass_lvl:?}"
        );
        assert!(
            bass_lvl.bass > 0.15,
            "expected strong bass energy, got {bass_lvl:?}"
        );

        let high_samples: Vec<f32> = (0..1024)
            .map(|i| (2.0 * std::f32::consts::PI * 4000.0 * (i as f32 / sr as f32)).sin() * 0.5)
            .collect();
        let src_hi = SamplesBuffer::new(
            NonZero::new(1).unwrap(),
            NonZero::new(sr).unwrap(),
            high_samples,
        );
        let mut metered_hi = AudioMeterSource::new(src_hi, meter.clone(), eq, eq_ver);
        for _ in metered_hi.by_ref() {}
        let hi_lvl = meter.snapshot();
        assert!(
            hi_lvl.level > 0.2,
            "expected non-trivial treble RMS, got {hi_lvl:?}"
        );
        assert!(
            hi_lvl.bass < bass_lvl.bass * 0.3,
            "expected treble bass < bass, got {hi_lvl:?} vs {bass_lvl:?}"
        );

        meter.active.store(false, Ordering::Relaxed);
        assert_eq!(meter.snapshot(), AudioLevel::default());
    }
}
