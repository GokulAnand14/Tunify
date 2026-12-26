//! Audio DSP pipeline adapted from Spotifast:
//! - 10-band Winamp-style peaking equalizer with coupled gain solver, preamp, stereo balance, and mono fold-down
//! - 8 ms look-ahead soft-knee limiter (-1 dBFS threshold, 2 dB soft knee)
//! - 512-sample Hann-windowed radix-2 FFT producing 16 log-spaced spectrum bands

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tunify_core::{EQ_BANDS_HZ, EqSettings};

const FLAT_THRESHOLD_DB: f32 = 0.05;
const SOLVED_LIMIT_DB: f64 = 36.0;

const LIMITER_THRESHOLD_DB: f64 = -1.0;
const LIMITER_KNEE_DB: f64 = 2.0;
const LIMITER_ATTACK_MS: f64 = 1.5;
const LIMITER_RELEASE_MS: f64 = 100.0;
const LIMITER_LOOKAHEAD_MS: f64 = 8.0;

pub const FFT_SIZE: usize = 512;
pub const SPECTRUM_BANDS: usize = 16;

pub type SharedEq = Arc<Mutex<EqSettings>>;

pub fn shared_eq() -> SharedEq {
    Arc::new(Mutex::new(EqSettings::default()))
}

fn band_widths_octaves_array() -> [f64; 10] {
    let mut octaves = [0.0; 10];
    for (slot, hz) in octaves.iter_mut().zip(EQ_BANDS_HZ.iter()) {
        *slot = f64::from(*hz).log2();
    }
    let mut widths = [0.0; 10];
    for (i, w) in widths.iter_mut().enumerate() {
        let below = i
            .checked_sub(1)
            .map_or(octaves[i] - 3.0, |idx| octaves[idx]);
        let above = octaves.get(i + 1).copied().unwrap_or(octaves[i] + 1.0);
        *w = (octaves[i] - below) / 2.0 + (above - octaves[i]) / 2.0;
    }
    widths
}

#[derive(Clone, Copy, Debug, Default)]
struct Biquad {
    sample_rate: f64,
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    fn passthrough(sample_rate: f64) -> Self {
        Self {
            sample_rate,
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            ..Self::default()
        }
    }

    fn copy_coeffs_from(&mut self, other: &Biquad) {
        self.sample_rate = other.sample_rate;
        self.b0 = other.b0;
        self.b1 = other.b1;
        self.b2 = other.b2;
        self.a1 = other.a1;
        self.a2 = other.a2;
    }

    fn peaking(hz: f64, width: f64, gain_db: f64, sample_rate: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = std::f64::consts::TAU * hz / sample_rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = if sin.abs() < 1e-9 {
            1e-6
        } else {
            sin * ((std::f64::consts::LN_2 / 2.0) * width * w0 / sin).sinh()
        };
        let a0 = 1.0 + alpha / a;
        Self {
            sample_rate,
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
            ..Self::default()
        }
    }

    fn gain_db_at(&self, hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / self.sample_rate;
        let (sin1, cos1) = w.sin_cos();
        let (sin2, cos2) = (2.0 * w).sin_cos();
        let num = (self.b0 + self.b1 * cos1 + self.b2 * cos2).powi(2)
            + (self.b1 * sin1 + self.b2 * sin2).powi(2);
        let den = (1.0 + self.a1 * cos1 + self.a2 * cos2).powi(2)
            + (self.a1 * sin1 + self.a2 * sin2).powi(2);
        10.0 * (num / den.max(1e-18)).log10()
    }

    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

fn filters_for(gains: &[f64; 10], widths: &[f64; 10], sample_rate: f64) -> [Biquad; 10] {
    let mut out = [Biquad::passthrough(sample_rate); 10];
    for (i, ((hz, width), gain)) in EQ_BANDS_HZ.iter().zip(widths).zip(gains).enumerate() {
        if gain.abs() > f64::from(FLAT_THRESHOLD_DB) && f64::from(*hz) < sample_rate * 0.49 {
            out[i] = Biquad::peaking(f64::from(*hz), *width, *gain, sample_rate);
        }
    }
    out
}

fn solve_10x10(mut matrix: [[f64; 10]; 10], mut rhs: [f64; 10]) -> [f64; 10] {
    let n = 10;
    for col in 0..n {
        let pivot = (col..n)
            .max_by(|a, b| matrix[*a][col].abs().total_cmp(&matrix[*b][col].abs()))
            .unwrap_or(col);
        matrix.swap(col, pivot);
        rhs.swap(col, pivot);
        let lead = matrix[col][col];
        if lead.abs() < 1e-12 {
            continue;
        }
        let pivot_row = matrix[col];
        let pivot_rhs = rhs[col];
        for row in col + 1..n {
            let factor = matrix[row][col] / lead;
            if factor == 0.0 {
                continue;
            }
            for (cell, above) in matrix[row][col..].iter_mut().zip(&pivot_row[col..]) {
                *cell -= factor * above;
            }
            rhs[row] -= factor * pivot_rhs;
        }
    }
    let mut solution = [0.0; 10];
    for row in (0..n).rev() {
        let mut sum = rhs[row];
        for k in row + 1..n {
            sum -= matrix[row][k] * solution[k];
        }
        let lead = matrix[row][row];
        solution[row] = if lead.abs() < 1e-12 { 0.0 } else { sum / lead };
    }
    solution
}

fn chain_at_rate(bands_db: &[f32; 10], sample_rate: f64) -> [Biquad; 10] {
    let widths = band_widths_octaves_array();
    let target: [f64; 10] = bands_db.map(f64::from);
    if target
        .iter()
        .all(|g| g.abs() <= f64::from(FLAT_THRESHOLD_DB))
    {
        return [Biquad::passthrough(sample_rate); 10];
    }

    let mut unit = [[0.0; 10]; 10];
    for (j, (hz, width)) in EQ_BANDS_HZ.iter().zip(widths).enumerate() {
        if f64::from(*hz) >= sample_rate * 0.49 {
            unit[j][j] = 1.0;
            continue;
        }
        let filter = Biquad::peaking(f64::from(*hz), width, 1.0, sample_rate);
        for (i, centre) in EQ_BANDS_HZ.iter().enumerate() {
            unit[i][j] = filter.gain_db_at(f64::from(*centre));
        }
    }

    let mut gains = target;
    for _ in 0..6 {
        let filters = filters_for(&gains, &widths, sample_rate);
        let mut residual = [0.0; 10];
        for (i, centre) in EQ_BANDS_HZ.iter().enumerate() {
            let played: f64 = filters
                .iter()
                .map(|f| f.gain_db_at(f64::from(*centre)))
                .sum();
            residual[i] = played - target[i];
        }
        if residual.iter().all(|r| r.abs() < 0.01) {
            break;
        }
        let step = solve_10x10(unit, residual);
        for (g, s) in gains.iter_mut().zip(step) {
            *g = (*g - s).clamp(-SOLVED_LIMIT_DB, SOLVED_LIMIT_DB);
        }
    }
    filters_for(&gains, &widths, sample_rate)
}

pub struct EqProcessor {
    sample_rate: f64,
    channels: usize,
    shared: SharedEq,
    version: Option<Arc<AtomicU64>>,
    applied_version: u64,
    applied: EqSettings,
    chains: Vec<[Biquad; 10]>,
    bands_active: bool,
    preamp_gain: f64,
}

impl EqProcessor {
    pub fn new(shared: SharedEq, sample_rate: u32, channels: usize) -> Self {
        let ch = channels.max(1);
        let sr = f64::from(sample_rate.max(1));
        let mut p = Self {
            sample_rate: sr,
            channels: ch,
            shared,
            version: None,
            applied_version: u64::MAX,
            applied: EqSettings::default(),
            chains: vec![[Biquad::passthrough(sr); 10]; ch],
            bands_active: false,
            preamp_gain: 1.0,
        };
        p.sync();
        p
    }

    pub fn with_version(mut self, version: Arc<AtomicU64>) -> Self {
        self.applied_version = version.load(Ordering::Acquire);
        self.version = Some(version);
        self
    }

    pub fn sync(&mut self) {
        if let Some(ref version) = self.version {
            let current = version.load(Ordering::Acquire);
            if current == self.applied_version {
                return;
            }
            self.applied_version = current;
        }
        let wanted = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .clamped();
        if wanted != self.applied {
            self.applied = wanted;
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        self.preamp_gain = 10f64.powf(f64::from(self.applied.preamp_db) / 20.0);
        self.bands_active = self
            .applied
            .bands_db
            .iter()
            .any(|g| g.abs() > FLAT_THRESHOLD_DB);
        let base_chain = chain_at_rate(&self.applied.bands_db, self.sample_rate);
        if self.chains.len() == self.channels {
            for chain in &mut self.chains {
                for (slot, next) in chain.iter_mut().zip(base_chain.iter()) {
                    slot.copy_coeffs_from(next);
                }
            }
        } else {
            self.chains = vec![base_chain; self.channels];
        }
    }

    pub fn reset(&mut self) {
        for chain in &mut self.chains {
            for f in chain {
                f.reset();
            }
        }
    }

    #[inline]
    pub fn process_frame(&mut self, frame: &mut [f64]) {
        if !self.applied.enabled {
            return;
        }
        let shaping = self.bands_active || (self.preamp_gain - 1.0).abs() >= 1e-6;
        let gains = self.applied.channel_gains();
        let is_stereo = frame.len() == 2;
        let placing = is_stereo && (self.applied.mono || gains != [1.0, 1.0]);
        if !shaping && !placing {
            return;
        }

        if shaping {
            for (sample, chain) in frame.iter_mut().zip(self.chains.iter_mut()) {
                let mut y = *sample * self.preamp_gain;
                if self.bands_active {
                    for filter in chain.iter_mut() {
                        y = filter.run(y);
                    }
                }
                *sample = y;
            }
        }

        if is_stereo {
            if self.applied.mono {
                let mid = (frame[0] + frame[1]) * 0.5;
                frame[0] = mid;
                frame[1] = mid;
            }
            if gains != [1.0, 1.0] {
                frame[0] *= gains[0];
                frame[1] *= gains[1];
            }
        }
    }
}

fn coeff(ms: f64, sample_rate: f64) -> f64 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-1.0 / (ms / 1000.0 * sample_rate)).exp()
    }
}

fn to_db(linear: f64) -> f64 {
    20.0 * linear.max(1e-12).log10()
}

fn from_db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

fn reduction_db(over_db: f64) -> f64 {
    if over_db <= -LIMITER_KNEE_DB * 0.5 {
        0.0
    } else if over_db >= LIMITER_KNEE_DB * 0.5 {
        over_db
    } else {
        let above = over_db + LIMITER_KNEE_DB * 0.5;
        (above * above) / (2.0 * LIMITER_KNEE_DB)
    }
}

/// Look-ahead soft-knee stereo-linked limiter preventing clipping from EQ boosts.
pub struct Limiter {
    gain: f64,
    attack: f64,
    release: f64,
    lookahead: usize,
    frame_idx: u64,
    held: VecDeque<[f64; 2]>,
    peak_window: VecDeque<(u64, f64)>,
}

impl Limiter {
    pub fn new(sample_rate: f64) -> Self {
        let lookahead = ((LIMITER_LOOKAHEAD_MS / 1000.0 * sample_rate).round() as usize).max(1);
        let mut held = VecDeque::with_capacity(lookahead + 1);
        held.resize(lookahead, [0.0; 2]);
        Self {
            gain: 1.0,
            attack: coeff(LIMITER_ATTACK_MS, sample_rate),
            release: coeff(LIMITER_RELEASE_MS, sample_rate),
            lookahead,
            frame_idx: 0,
            held,
            peak_window: VecDeque::with_capacity(lookahead + 1),
        }
    }

    pub fn reset(&mut self) {
        self.gain = 1.0;
        self.frame_idx = 0;
        for f in &mut self.held {
            *f = [0.0; 2];
        }
        self.peak_window.clear();
    }

    #[inline]
    pub fn process_stereo_frame(&mut self, left: f64, right: f64, full_scale: f64) -> [f64; 2] {
        if !(full_scale.is_finite() && full_scale > 0.0) {
            return [left, right];
        }
        let threshold_db = to_db(full_scale) + LIMITER_THRESHOLD_DB;
        let peak = left.abs().max(right.abs());
        while let Some(&(_, p)) = self.peak_window.back() {
            if p <= peak {
                self.peak_window.pop_back();
            } else {
                break;
            }
        }
        self.peak_window.push_back((self.frame_idx, peak));
        if self.frame_idx >= self.lookahead as u64 {
            let expire = self.frame_idx - self.lookahead as u64;
            while let Some(&(idx, _)) = self.peak_window.front() {
                if idx <= expire {
                    self.peak_window.pop_front();
                } else {
                    break;
                }
            }
        }
        let window_peak = self.peak_window.front().map_or(peak, |&(_, p)| p);
        self.frame_idx += 1;

        let target = from_db(-reduction_db(to_db(window_peak) - threshold_db));
        let k = if target < self.gain {
            self.attack
        } else {
            self.release
        };
        self.gain += (target - self.gain) * k;

        self.held.push_back([left, right]);
        let due = self.held.pop_front().unwrap_or([0.0; 2]);
        [
            (due[0] * self.gain).clamp(-full_scale, full_scale),
            (due[1] * self.gain).clamp(-full_scale, full_scale),
        ]
    }
}

/// 512-sample Hann-windowed radix-2 FFT producing 16 log-spaced spectrum bands.
pub struct SpectrumAnalyser {
    bit_reversed: Vec<usize>,
    hann: Vec<f32>,
    twiddles: Vec<(f32, f32)>,
    real: Vec<f32>,
    imag: Vec<f32>,
    magnitudes: Vec<f32>,
    smooth_bands: [f32; SPECTRUM_BANDS],
}

impl Default for SpectrumAnalyser {
    fn default() -> Self {
        Self::new(FFT_SIZE)
    }
}

impl SpectrumAnalyser {
    pub fn new(n: usize) -> Self {
        let n = if n >= 2 && n.is_power_of_two() {
            n
        } else {
            tracing::warn!(
                requested = n,
                fallback = FFT_SIZE,
                "SpectrumAnalyser size must be a power of two >= 2"
            );
            FFT_SIZE
        };
        let mut bit_reversed: Vec<usize> = (0..n).collect();
        let mut j = 0;
        for i in 0..n {
            if j > i {
                bit_reversed.swap(i, j);
            }
            let mut m = n >> 1;
            while m >= 1 && j >= m {
                j -= m;
                m >>= 1;
            }
            j += m;
        }
        let hann = (0..n)
            .map(|i| {
                let phase = i as f32 / n as f32 * std::f32::consts::TAU;
                0.5 * (1.0 - phase.cos())
            })
            .collect();
        let mut twiddles = Vec::new();
        let mut size = 2;
        while size <= n {
            let theta = -std::f32::consts::TAU / size as f32;
            twiddles.push((theta.cos(), theta.sin()));
            size <<= 1;
        }
        Self {
            bit_reversed,
            hann,
            twiddles,
            real: vec![0.0; n],
            imag: vec![0.0; n],
            magnitudes: vec![0.0; n / 2],
            smooth_bands: [0.0; SPECTRUM_BANDS],
        }
    }

    pub fn reset(&mut self) {
        self.smooth_bands = [0.0; SPECTRUM_BANDS];
    }

    pub fn fft_size(&self) -> usize {
        self.real.len()
    }

    pub fn compute_bands(&mut self, mono_samples: &[f32]) -> [f32; SPECTRUM_BANDS] {
        let n = self.real.len();
        for i in 0..n {
            let from = self.bit_reversed[i];
            self.real[i] = mono_samples.get(from).copied().unwrap_or(0.0) * self.hann[from];
            self.imag[i] = 0.0;
        }

        let mut size = 2;
        let mut stage = 0;
        while size <= n {
            let (wpr, wpi) = self.twiddles[stage];
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            let half = size >> 1;
            for m in 0..half {
                let mut i = m;
                while i < n {
                    let j = i + half;
                    let tr = wr * self.real[j] - wi * self.imag[j];
                    let ti = wr * self.imag[j] + wi * self.real[j];
                    self.real[j] = self.real[i] - tr;
                    self.imag[j] = self.imag[i] - ti;
                    self.real[i] += tr;
                    self.imag[i] += ti;
                    i += size;
                }
                let prev = wr;
                wr = wr * wpr - wi * wpi;
                wi = wi * wpr + prev * wpi;
            }
            size <<= 1;
            stage += 1;
        }

        let scale = 2.0 / n as f32;
        for (i, slot) in self.magnitudes.iter_mut().enumerate() {
            *slot = (self.real[i] * self.real[i] + self.imag[i] * self.imag[i]).sqrt() * scale;
        }

        let bins = self.magnitudes.len().max(2);
        let min_bin = 1.0f32;
        let max_bin = (bins - 1) as f32;
        for band in 0..SPECTRUM_BANDS {
            let t0 = band as f32 / SPECTRUM_BANDS as f32;
            let t1 = (band + 1) as f32 / SPECTRUM_BANDS as f32;
            let b0 = (min_bin * (max_bin / min_bin).powf(t0)).floor() as usize;
            let b1 = ((min_bin * (max_bin / min_bin).powf(t1)).ceil() as usize).max(b0 + 1);
            let mut peak = 0.0f32;
            for idx in b0.min(bins - 1)..b1.min(bins) {
                if self.magnitudes[idx] > peak {
                    peak = self.magnitudes[idx];
                }
            }
            // Mild treble tilt so hi-hats/harmonics remain visible alongside bass.
            let tilt = 1.0 + (band as f32 / SPECTRUM_BANDS as f32) * 1.6;
            let db = 20.0 * (peak * tilt).max(1e-5).log10();
            let norm = ((db + 52.0) / 48.0).clamp(0.0, 1.0).powf(0.85);
            let coeff = if norm > self.smooth_bands[band] {
                0.55
            } else {
                0.22
            };
            self.smooth_bands[band] += (norm - self.smooth_bands[band]) * coeff;
        }
        self.smooth_bands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coupled_eq_hits_requested_curve_accurately() {
        let bands = [6.0, 4.0, 0.0, -3.0, 0.0, 3.0, 6.0, 4.0, 2.0, 0.0];
        let filters = chain_at_rate(&bands, 44_100.0);
        for (hz, target) in EQ_BANDS_HZ.iter().zip(bands) {
            let played: f64 = filters.iter().map(|f| f.gain_db_at(f64::from(*hz))).sum();
            assert!(
                (played - f64::from(target)).abs() < 0.25,
                "at {hz} Hz got {played:.2} dB, expected {target:.2} dB"
            );
        }
    }

    #[test]
    fn limiter_prevents_clipping_and_leaves_quiet_audio_clean() {
        let mut lim = Limiter::new(44_100.0);
        for _ in 0..1000 {
            let out = lim.process_stereo_frame(0.4, -0.4, 1.0);
            assert!(out[0].abs() <= 0.4001 && out[1].abs() <= 0.4001);
        }
        let mut max_out = 0.0f64;
        for _ in 0..20_000 {
            let out = lim.process_stereo_frame(4.0, -4.0, 1.0);
            max_out = max_out.max(out[0].abs()).max(out[1].abs());
            assert!(out[0].abs() <= 1.0 && out[1].abs() <= 1.0);
        }
        assert!(max_out <= 1.0);
    }

    #[test]
    fn spectrum_analyser_detects_low_vs_high_frequency_energy() {
        let sr = 44_100.0f32;
        let low: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (std::f32::consts::TAU * 120.0 * (i as f32 / sr)).sin() * 0.6)
            .collect();
        let mut spec = SpectrumAnalyser::new(FFT_SIZE);
        let low_bands = spec.compute_bands(&low);
        assert!(low_bands[0] > low_bands[14] || low_bands[1] > low_bands[14]);

        let high: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (std::f32::consts::TAU * 8000.0 * (i as f32 / sr)).sin() * 0.6)
            .collect();
        let mut spec_hi = SpectrumAnalyser::new(FFT_SIZE);
        let hi_bands = spec_hi.compute_bands(&high);
        assert!(hi_bands[13] > hi_bands[0] || hi_bands[14] > hi_bands[0]);
    }

    #[test]
    fn eq_bypass_skips_mono_and_balance_and_protects_surround() {
        let eq = shared_eq();
        {
            let mut g = eq.lock().unwrap();
            g.enabled = false;
            g.mono = true;
            g.balance = 1.0;
            g.preamp_db = 6.0;
        }
        let mut proc = EqProcessor::new(eq.clone(), 44_100, 2);
        let mut frame = [0.25, -0.5];
        proc.process_frame(&mut frame);
        assert_eq!(frame, [0.25, -0.5]);

        // Enabling applies mono + balance on stereo frames.
        {
            let mut g = eq.lock().unwrap();
            g.enabled = true;
            g.preamp_db = 0.0;
        }
        proc.sync();
        let mut stereo = [0.2, 0.8];
        proc.process_frame(&mut stereo);
        assert!((stereo[0] - 0.0).abs() < 1e-6);
        assert!((stereo[1] - 0.5).abs() < 1e-6);

        // On >2 channel frames, mono/balance must not corrupt channels.
        let mut surround = EqProcessor::new(eq, 44_100, 6);
        let mut ch6 = [0.1, 0.9, 0.3, 0.4, 0.5, 0.6];
        surround.process_frame(&mut ch6);
        assert_eq!(ch6, [0.1, 0.9, 0.3, 0.4, 0.5, 0.6]);
    }

    #[test]
    fn eq_live_update_preserves_delay_lines_and_respects_generation_counter() {
        let eq = shared_eq();
        let ver = Arc::new(AtomicU64::new(1));
        {
            let mut g = eq.lock().unwrap();
            g.enabled = true;
            g.bands_db[0] = 3.0;
        }
        let mut proc = EqProcessor::new(eq.clone(), 44_100, 2).with_version(ver.clone());
        // Seed delay lines.
        let mut f = [0.5, 0.5];
        proc.process_frame(&mut f);
        let state_before = (proc.chains[0][0].x1, proc.chains[0][0].y1);
        assert!(state_before.0 != 0.0 && state_before.1 != 0.0);

        // Without bumping version, sync() does not lock or apply changes.
        eq.lock().unwrap().bands_db[0] = 9.0;
        proc.sync();
        assert!((proc.applied.bands_db[0] - 3.0).abs() < 1e-6);

        // Bumping version updates coefficients while keeping delay lines intact.
        ver.fetch_add(1, Ordering::Release);
        proc.sync();
        assert!((proc.applied.bands_db[0] - 9.0).abs() < 1e-6);
        let state_after = (proc.chains[0][0].x1, proc.chains[0][0].y1);
        assert_eq!(state_after, state_before);
    }

    #[test]
    fn limiter_holds_gain_across_lookahead_window_for_short_spike() {
        let sr = 44_100.0;
        let mut lim = Limiter::new(sr);
        let lookahead = lim.lookahead;
        // Inject a single huge spike followed by silence.
        let _ = lim.process_stereo_frame(5.0, -5.0, 1.0);
        let mut gain_when_spike_exits = 1.0;
        for i in 0..lookahead {
            let out = lim.process_stereo_frame(0.0, 0.0, 1.0);
            if i == lookahead - 1 {
                gain_when_spike_exits = lim.gain;
                assert!(
                    out[0].abs() <= 1.0 && out[1].abs() <= 1.0,
                    "spike output exceeded full scale: {out:?}"
                );
            }
        }
        assert!(
            gain_when_spike_exits < 0.3,
            "expected limiter to hold reduction while spike is in lookahead, got gain={gain_when_spike_exits}"
        );
    }

    #[test]
    fn spectrum_analyser_guards_invalid_sizes() {
        assert_eq!(SpectrumAnalyser::new(0).fft_size(), FFT_SIZE);
        assert_eq!(SpectrumAnalyser::new(1).fft_size(), FFT_SIZE);
        assert_eq!(SpectrumAnalyser::new(300).fft_size(), FFT_SIZE);
        assert_eq!(SpectrumAnalyser::new(256).fft_size(), 256);
    }
}
