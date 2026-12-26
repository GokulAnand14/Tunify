"""
Synthesizes the Tunify promo soundtrack:
- Beethoven's Für Elise (WoO 59) A-section + B-section on physical-modeled felt grand piano
- Vinyl needle-drop + subtle analog crackle bed (0.0s -> 5.0s solo, then warm glue)
- Modern 3/8 -> 12/8 sub-bass + tight dry kick/rim/shaker drop at 5.0s
- Tactile mechanical foley aligned to scene transitions
- Runs librosa beat & onset analysis -> src/analysis/beat_data.json
"""
import json
import os
import numpy as np
import soundfile as sf
import librosa
from scipy.signal import butter, sosfilt, fftconvolve

SR = 48000
DUR = 41.5
RNG = np.random.default_rng(42)

NOTE_MAP = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}


def midi(name: str) -> int:
    letter = name[0].upper()
    rest = name[1:]
    acc = 0
    if rest.startswith("#"):
        acc = 1
        rest = rest[1:]
    elif rest.startswith("b"):
        acc = -1
        rest = rest[1:]
    octave = int(rest)
    return 12 * (octave + 1) + NOTE_MAP[letter] + acc


def midi_to_hz(m: float) -> float:
    return 440.0 * (2.0 ** ((m - 69.0) / 12.0))


def hp(x, f, order=2):
    return sosfilt(butter(order, f, btype="high", fs=SR, output="sos"), x)


def lp(x, f, order=2):
    return sosfilt(butter(order, f, btype="low", fs=SR, output="sos"), x)


def bp(x, lo, hi, order=2):
    return sosfilt(butter(order, [lo, hi], btype="band", fs=SR, output="sos"), x)


def felt_piano_note(pitch_name: str, dur: float, vel: float = 0.75, pedal: bool = True) -> np.ndarray:
    """
    Physical-inspired felt grand piano synthesis:
    - 3 slightly detuned strings per key (inharmonicity B coefficient)
    - Velocity-dependent spectral brightness
    - Soft felt hammer transient thud
    - Frequency-dependent harmonic decay
    """
    m = midi(pitch_name)
    f0 = midi_to_hz(m)
    release = 1.65 if pedal else 0.35
    # High notes decay faster naturally
    pitch_scale = np.clip(60.0 / max(m, 24), 0.35, 1.8)
    total_dur = dur + release * pitch_scale
    n = int(total_dur * SR)
    t = np.arange(n, dtype=np.float32) / SR

    # Inharmonicity factor B (piano string stiffness)
    B = 0.00018 * (2.0 ** ((m - 60) / 24.0))
    n_harmonics = min(14, int((SR * 0.42) / max(f0, 30.0)))
    sig = np.zeros(n, dtype=np.float32)

    # 3-unison string detuning in cents
    detunes = [-0.9, 0.0, 1.1] if m > 42 else [0.0, 0.7]
    for det_cents in detunes:
        det_ratio = 2.0 ** (det_cents / 1200.0)
        str_sig = np.zeros(n, dtype=np.float32)
        for k in range(1, n_harmonics + 1):
            fk = f0 * det_ratio * k * np.sqrt(1.0 + B * k * k)
            if fk >= SR * 0.45:
                break
            # Felt piano rolls off upper harmonics smoothly; louder velocity = brighter
            roll = (1.0 / (k ** (1.35 - 0.35 * vel))) * np.exp(-k * (0.14 - 0.05 * vel))
            tau = (2.6 * pitch_scale) / (1.0 + 0.38 * (k ** 1.25))
            phase = RNG.uniform(0, 2 * np.pi)
            str_sig += (roll * np.exp(-t / tau) * np.sin(2 * np.pi * fk * t + phase)).astype(np.float32)
        sig += str_sig / len(detunes)

    # Hammer felt thud (wood/felt transient)
    hammer_n = min(n, int(0.035 * SR))
    ht = np.arange(hammer_n, dtype=np.float32) / SR
    noise_burst = RNG.standard_normal(hammer_n).astype(np.float32)
    hammer = lp(noise_burst, min(900 + vel * 1600, 3200)) * np.exp(-ht / 0.006) * (0.18 * vel)
    sig[:hammer_n] += hammer

    # Attack ramp + damper release envelope after `dur`
    att_n = max(1, int(0.005 * SR))
    env = np.ones(n, dtype=np.float32)
    env[:att_n] = np.linspace(0.0, 1.0, att_n, dtype=np.float32) ** 0.7
    rel_idx = int(dur * SR)
    if rel_idx < n:
        rt = t[rel_idx:] - dur
        damper_tau = 0.72 if pedal else 0.14
        env[rel_idx:] = np.exp(-rt / damper_tau)
        tail_fade = min(n - rel_idx, int(0.04 * SR))
        env[-tail_fade:] *= np.linspace(1.0, 0.0, tail_fade, dtype=np.float32)

    return (sig * env * (0.28 + 0.72 * vel)).astype(np.float32)


def add_stereo(buf: np.ndarray, mono: np.ndarray, t_sec: float, gain: float = 1.0, pan: float = 0.0):
    start = int(round(t_sec * SR))
    if start < 0 or start >= len(buf):
        return
    end = min(len(buf), start + len(mono))
    chunk = mono[: end - start] * gain
    theta = (pan + 1.0) * 0.25 * np.pi
    buf[start:end, 0] += chunk * np.cos(theta)
    buf[start:end, 1] += chunk * np.sin(theta)


def room_reverb(stereo: np.ndarray, rt60: float = 1.4, wet: float = 0.22) -> np.ndarray:
    ir_len = int(rt60 * SR)
    t = np.arange(ir_len, dtype=np.float32) / SR
    decay = np.exp(-6.9 * t / rt60)
    ir_l = lp((RNG.standard_normal(ir_len) * decay).astype(np.float32), 4600)
    ir_r = lp((RNG.standard_normal(ir_len) * decay).astype(np.float32), 4400)
    # Predelay 18ms
    pd = int(0.018 * SR)
    ir_l[:pd] = 0
    ir_r[:pd] = 0
    ir_l /= np.sqrt(np.sum(ir_l ** 2) + 1e-9)
    ir_r /= np.sqrt(np.sum(ir_r ** 2) + 1e-9)
    wet_l = fftconvolve(stereo[:, 0], ir_l, mode="full")[: len(stereo)]
    wet_r = fftconvolve(stereo[:, 1], ir_r, mode="full")[: len(stereo)]
    return stereo * (1.0 - wet) + np.column_stack([wet_l, wet_r]) * wet


def synth_kick(vel: float = 1.0) -> np.ndarray:
    d = 0.28
    t = np.arange(int(d * SR), dtype=np.float32) / SR
    freq = 44.0 + 115.0 * np.exp(-t / 0.024)
    phase = 2 * np.pi * np.cumsum(freq) / SR
    body = np.sin(phase) * np.exp(-t / 0.095)
    click = lp(RNG.standard_normal(len(t)).astype(np.float32), 2400) * np.exp(-t / 0.004) * 0.25
    out = np.tanh((body + click) * 1.35) * 0.85 * vel
    out[-240:] *= np.linspace(1, 0, 240, dtype=np.float32)
    return out.astype(np.float32)


def synth_rim_snare(vel: float = 0.7) -> np.ndarray:
    d = 0.14
    t = np.arange(int(d * SR), dtype=np.float32) / SR
    body = np.sin(2 * np.pi * 195.0 * t * np.exp(-t * 4.0)) * np.exp(-t / 0.022) * 0.55
    snap = bp(RNG.standard_normal(len(t)).astype(np.float32), 1400, 6500) * np.exp(-t / 0.032) * 0.65
    return (body + snap) * vel


def synth_shaker(vel: float = 0.35) -> np.ndarray:
    d = 0.055
    t = np.arange(int(d * SR), dtype=np.float32) / SR
    noise = bp(RNG.standard_normal(len(t)).astype(np.float32), 5500, 12500)
    env = np.sin(np.pi * np.minimum(t / 0.015, 1.0)) * np.exp(-t / 0.018)
    return (noise * env * vel).astype(np.float32)


def synth_sub_bass(pitch_name: str, dur: float, vel: float = 0.65) -> np.ndarray:
    f0 = midi_to_hz(midi(pitch_name))
    n = int(dur * SR)
    t = np.arange(n, dtype=np.float32) / SR
    sig = (np.sin(2 * np.pi * f0 * t) * 0.78 + np.sin(2 * np.pi * 2 * f0 * t) * 0.22).astype(np.float32)
    att = min(n, int(0.012 * SR))
    rel = min(n, int(0.06 * SR))
    env = np.ones(n, dtype=np.float32)
    env[:att] = np.linspace(0, 1, att, dtype=np.float32)
    env[-rel:] = np.linspace(1, 0, rel, dtype=np.float32)
    return (np.tanh(sig * 1.2) * env * vel).astype(np.float32)


def vinyl_crackle_bed(dur: float) -> np.ndarray:
    n = int(dur * SR)
    dust = RNG.standard_normal(n).astype(np.float32)
    pops = (RNG.random(n) > 0.9994).astype(np.float32) * RNG.uniform(0.4, 1.0, n).astype(np.float32)
    bed = lp(dust, 1800) * 0.0045 + bp(pops, 1200, 6200) * 0.035
    return np.column_stack([bed, np.roll(bed, 180) * 0.92]).astype(np.float32)


def needle_drop_sfx() -> np.ndarray:
    d = 0.35
    t = np.arange(int(d * SR), dtype=np.float32) / SR
    thump = np.sin(2 * np.pi * 88 * t * np.exp(-t * 3)) * np.exp(-t / 0.045) * 0.7
    scratch = bp(RNG.standard_normal(len(t)).astype(np.float32), 900, 4800) * np.exp(-t / 0.03) * 0.55
    return (thump + scratch).astype(np.float32)


def switch_click_sfx(pitch: float = 1.0) -> np.ndarray:
    d = 0.045
    t = np.arange(int(d * SR), dtype=np.float32) / SR
    tr = hp(RNG.standard_normal(len(t)).astype(np.float32), 2600) * np.exp(-t / 0.0018) * 0.7
    res = np.sin(2 * np.pi * 2400 * pitch * t) * np.exp(-t / 0.008) * 0.4
    body = np.sin(2 * np.pi * 220 * pitch * t) * np.exp(-t / 0.01) * 0.35
    return (tr + res + body).astype(np.float32)


def whoosh_sfx(d: float = 0.32) -> np.ndarray:
    n = int(d * SR)
    t = np.arange(n, dtype=np.float32) / SR
    noise = bp(RNG.standard_normal(n).astype(np.float32), 350, 3200)
    env = (np.sin(np.pi * t / d) ** 2) * 0.35
    return (noise * env).astype(np.float32)


# --- Für Elise Score Builder ---
# Grid: 1 bar of 3/8 = 1.000s, so 1 sixteenth-note = 1/6 s = 0.1666667s, 1 eighth = 1/3 s
SIX = 1.0 / 6.0


def build_fur_elise_events():
    """Returns list of (t_sec, note, dur_sec, vel, pedal)."""
    ev = []

    def add_a_phrase(t0: float, ending: str = "first", oct_shift: int = 0, vel_scale: float = 1.0):
        def n(name):
            if oct_shift == 0:
                return name
            return name[:-1] + str(int(name[-1]) + oct_shift)

        # Pickup (2 sixteenths before bar 1)
        mel1 = [
            (0, n("E5"), SIX * 0.95, 0.62),
            (1, n("D#5"), SIX * 0.95, 0.58),
            # Bar 1
            (2, n("E5"), SIX * 0.95, 0.68),
            (3, n("D#5"), SIX * 0.95, 0.60),
            (4, n("E5"), SIX * 0.95, 0.67),
            (5, n("B4"), SIX * 0.95, 0.62),
            (6, n("D5"), SIX * 0.95, 0.66),
            (7, n("C5"), SIX * 0.95, 0.63),
            # Bar 2
            (8, n("A4"), SIX * 2.1, 0.72),
            (11, n("C4"), SIX * 0.95, 0.54),
            (12, n("E4"), SIX * 0.95, 0.58),
            (13, n("A4"), SIX * 0.95, 0.66),
            # Bar 3
            (14, n("B4"), SIX * 2.1, 0.70),
            (17, n("E4"), SIX * 0.95, 0.55),
            (18, n("G#4"), SIX * 0.95, 0.60),
            (19, n("B4"), SIX * 0.95, 0.68),
            # Bar 4
            (20, n("C5"), SIX * 2.1, 0.75),
            (23, n("E4"), SIX * 0.95, 0.56),
        ]
        if ending == "first":
            # Pickup + motif repeat into C5-B4-A4
            mel2 = [
                (24, n("E5"), SIX * 0.95, 0.66),
                (25, n("D#5"), SIX * 0.95, 0.60),
                (26, n("E5"), SIX * 0.95, 0.70),
                (27, n("D#5"), SIX * 0.95, 0.62),
                (28, n("E5"), SIX * 0.95, 0.69),
                (29, n("B4"), SIX * 0.95, 0.63),
                (30, n("D5"), SIX * 0.95, 0.68),
                (31, n("C5"), SIX * 0.95, 0.64),
                (32, n("A4"), SIX * 2.1, 0.73),
                (35, n("C4"), SIX * 0.95, 0.55),
                (36, n("E4"), SIX * 0.95, 0.60),
                (37, n("A4"), SIX * 0.95, 0.68),
                (38, n("B4"), SIX * 2.1, 0.71),
                (41, n("E4"), SIX * 0.95, 0.58),
                (42, n("C5"), SIX * 0.95, 0.68),
                (43, n("B4"), SIX * 0.95, 0.65),
                (44, n("A4"), SIX * 2.6, 0.76),
            ]
            mel1.extend(mel2)
            lh = [
                (8, "A2", SIX * 5.0, 0.56), (9, "E3", SIX * 3.5, 0.46), (10, "A3", SIX * 2.5, 0.48),
                (14, "E2", SIX * 5.0, 0.56), (15, "E3", SIX * 3.5, 0.46), (16, "G#3", SIX * 2.5, 0.48),
                (20, "A2", SIX * 5.0, 0.58), (21, "E3", SIX * 3.5, 0.48), (22, "A3", SIX * 2.5, 0.50),
                (32, "A2", SIX * 5.0, 0.58), (33, "E3", SIX * 3.5, 0.48), (34, "A3", SIX * 2.5, 0.50),
                (38, "E2", SIX * 5.0, 0.58), (39, "E3", SIX * 3.5, 0.48), (40, "G#3", SIX * 2.5, 0.50),
                (44, "A2", SIX * 4.5, 0.62), (45, "E3", SIX * 3.5, 0.50), (46, "A3", SIX * 3.0, 0.52),
            ]
        else:
            lh = [
                (8, "A2", SIX * 5.0, 0.58), (9, "E3", SIX * 3.5, 0.46), (10, "A3", SIX * 2.5, 0.48),
                (14, "E2", SIX * 5.0, 0.58), (15, "E3", SIX * 3.5, 0.46), (16, "G#3", SIX * 2.5, 0.48),
                (20, "A2", SIX * 5.0, 0.60), (21, "E3", SIX * 3.5, 0.48), (22, "A3", SIX * 2.5, 0.50),
            ]

        for step, pitch, d, v in mel1 + lh:
            # Tiny human micro-timing in solo intro
            jitter = RNG.uniform(-0.005, 0.005) if t0 < 4.5 else RNG.uniform(-0.002, 0.002)
            ev.append((t0 + step * SIX + jitter, pitch, d, min(0.95, v * vel_scale), True))

    def add_b_phrase(t0: float, vel_scale: float = 1.0):
        """Für Elise B-section (C major bright contrast): B4-C5-D5-E5 -> G4-F5-E5-D5 -> F4-E5-D5-C5 -> E4-D5-C5-B4."""
        mel = [
            # Pickup
            (0, "B4", SIX * 0.95, 0.62), (1, "C5", SIX * 0.95, 0.65), (2, "D5", SIX * 0.95, 0.68),
            # Bar 1: C5.. G4 F5 E5 D5
            (3, "C5", SIX * 2.8, 0.78), (6, "G4", SIX * 0.95, 0.58),
            (7, "F5", SIX * 0.95, 0.78), (8, "E5", SIX * 0.95, 0.72), (9, "D5", SIX * 0.95, 0.68),
            # Bar 2: B4.. F4 E5 D5 C5
            (10, "B4", SIX * 2.8, 0.74), (13, "F4", SIX * 0.95, 0.56),
            (14, "E5", SIX * 0.95, 0.76), (15, "D5", SIX * 0.95, 0.70), (16, "C5", SIX * 0.95, 0.68),
            # Bar 3: A4.. E4 D5 C5 B4
            (17, "A4", SIX * 2.8, 0.72), (20, "E4", SIX * 0.95, 0.56),
            (21, "D5", SIX * 0.95, 0.74), (22, "C5", SIX * 0.95, 0.68), (23, "B4", SIX * 0.95, 0.66),
            # Bar 4: E4 -> E5 -> D#5 E5
            (24, "E4", SIX * 1.5, 0.64), (26, "E5", SIX * 1.8, 0.76),
            (28, "E4", SIX * 0.95, 0.58), (29, "E5", SIX * 0.95, 0.72),
            (30, "D#5", SIX * 0.95, 0.65), (31, "E5", SIX * 0.95, 0.72),
            (32, "D#5", SIX * 0.95, 0.65), (33, "E5", SIX * 0.95, 0.72),
            (34, "D#5", SIX * 0.95, 0.64), (35, "E5", SIX * 0.95, 0.70),
        ]
        lh = [
            (3, "C3", SIX * 4.5, 0.60), (4, "G3", SIX * 3.5, 0.48), (5, "C4", SIX * 3.0, 0.50),
            (10, "G2", SIX * 4.5, 0.60), (11, "G3", SIX * 3.5, 0.48), (12, "B3", SIX * 3.0, 0.50),
            (17, "A2", SIX * 4.5, 0.60), (18, "E3", SIX * 3.5, 0.48), (19, "A3", SIX * 3.0, 0.50),
            (24, "E2", SIX * 5.0, 0.62), (26, "E3", SIX * 4.0, 0.52),
        ]
        for step, pitch, d, v in mel + lh:
            ev.append((t0 + step * SIX, pitch, d, min(0.95, v * vel_scale), True))

    # 1.00s - 5.00s: Opening solo hook (4 bars = 24 sixteenths -> lands on C5 before Beat Drop!)
    add_a_phrase(1.00, ending="short", vel_scale=0.90)
    # 5.00s - 13.00s: Hero Deck Reveal (full 8-bar A section, two repeats)
    add_a_phrase(5.00, ending="first", vel_scale=1.0)
    # 13.00s - 21.00s: Theme Flip + Synced Lyrics (8-bar A section, upper sparkle doubling)
    add_a_phrase(13.00, ending="first", vel_scale=1.04)
    # 21.00s - 27.00s: B-section bright Manim Signal Pipeline!
    add_b_phrase(21.00, vel_scale=1.05)
    # 27.00s - 35.00s: Driving A-theme return (Multi-platform Desktop + Android + GPL-3.0)
    add_a_phrase(27.00, ending="first", vel_scale=1.08)
    # 35.00s - 38.50s: Final motif cadence -> A minor chord hold at 38.00s
    add_a_phrase(35.00, ending="short", vel_scale=1.02)
    # Final resolving A-minor chord at 38.33s (rings out through 41.5s)
    for pitch, v in [("A2", 0.72), ("E3", 0.62), ("A3", 0.68), ("C4", 0.64), ("E4", 0.68), ("A4", 0.80)]:
        ev.append((38.333, pitch, 3.0, v, True))
    return ev


def main():
    os.makedirs("apps/promo/public/audio", exist_ok=True)
    os.makedirs("apps/promo/src/analysis", exist_ok=True)

    piano_buf = np.zeros((int(DUR * SR), 2), dtype=np.float32)
    for t_sec, pitch, d, vel, pedal in build_fur_elise_events():
        note = felt_piano_note(pitch, d, vel, pedal=pedal)
        # Natural stereo image: low notes left, high notes right
        m = midi(pitch)
        pan = float(np.clip((m - 60) / 30.0, -0.55, 0.55))
        add_stereo(piano_buf, note, t_sec, gain=0.44, pan=pan)

    piano_buf = room_reverb(piano_buf, rt60=1.55, wet=0.24)

    # Rhythm & sub-bass section (5.0s -> 38.33s, 3/8 pulse = 1.000s/bar, beat every 0.3333s or 0.5s!)
    # Let's drive a crisp 1.000s bar = 3 eighth-note beats (0.000, +0.333, +0.667) -> 180 BPM eighth / 60 BPM bar!
    groove_buf = np.zeros((int(DUR * SR), 2), dtype=np.float32)
    kick = synth_kick(0.92)
    rim = synth_rim_snare(0.55)
    shaker = synth_shaker(0.28)

    # Groove starts at t=5.00s (Bar 5 = Hero Reveal Drop!), ducks at 21.00-22.00 transition, builds into 38.33s
    for bar in range(5, 38):
        t_bar = float(bar)
        if bar in (20,):  # brief breath bar before B-section Manim lift
            continue
        # Downbeat kick on every bar
        add_stereo(groove_buf, kick, t_bar, gain=0.68, pan=0.0)
        # Syncopated kick on 3rd eighth (+0.667s) every even bar
        if bar % 2 == 1:
            add_stereo(groove_buf, kick, t_bar + 2.0 / 3.0, gain=0.45, pan=0.0)
        # Rim/snare accent on beat 2 (+0.333s) and +0.833s
        add_stereo(groove_buf, rim, t_bar + 1.0 / 3.0, gain=0.42, pan=0.14)
        # Crisp 16th-note shaker pocket
        for sub in range(6):
            v_sh = 0.22 if sub % 2 == 0 else 0.12
            add_stereo(groove_buf, shaker, t_bar + sub * SIX, gain=v_sh, pan=-0.18)

    # Warm sub-bass progression tracking Beethoven's harmony (A2 / E2 / C3 / G2)
    sub_prog = [
        (5.00, "A1", 2.0), (7.00, "E2", 1.0), (8.00, "A1", 2.0), (10.00, "E2", 1.0), (11.00, "A1", 2.0),
        (13.00, "A1", 2.0), (15.00, "E2", 1.0), (16.00, "A1", 2.0), (18.00, "E2", 1.0), (19.00, "A1", 1.8),
        (21.33, "C2", 1.33), (22.67, "G1", 1.33), (24.00, "A1", 1.33), (25.33, "E2", 1.67),
        (27.00, "A1", 2.0), (29.00, "E2", 1.0), (30.00, "A1", 2.0), (32.00, "E2", 1.0), (33.00, "A1", 2.0),
        (35.00, "A1", 1.33), (36.33, "E2", 1.0), (37.33, "A1", 1.0), (38.33, "A1", 2.8),
    ]
    for t_s, pitch, d in sub_prog:
        add_stereo(groove_buf, synth_sub_bass(pitch, d, 0.55), t_s, gain=0.44, pan=0.0)

    # Tactile foley & vinyl atmosphere
    fx_buf = vinyl_crackle_bed(DUR)
    # Needle drop right before music starts (0.18s)
    add_stereo(fx_buf, needle_drop_sfx(), 0.18, gain=0.55, pan=-0.08)
    # Mechanical switch clicks on Theme Flip (13.0s, 15.67s, 18.33s) and Scene cuts
    for t_click, p in [(5.00, 0.9), (13.00, 1.0), (15.667, 1.15), (18.333, 1.3), (21.00, 0.95), (27.00, 1.05), (35.00, 0.85)]:
        add_stereo(fx_buf, switch_click_sfx(p), t_click, gain=0.46, pan=0.05)
    for t_w in [4.72, 12.72, 20.72, 26.72, 34.72]:
        add_stereo(fx_buf, whoosh_sfx(0.32), t_w, gain=0.35, pan=0.0)

    mix = piano_buf + groove_buf + fx_buf
    # Soft master limiter + fade out tail
    fade_n = int(1.2 * SR)
    mix[-fade_n:] *= np.linspace(1.0, 0.0, fade_n, dtype=np.float32)[:, None]
    peak = np.max(np.abs(mix))
    if peak > 0.01:
        mix = np.tanh(mix / (peak * 0.95)) * 0.92

    wav_path = "apps/promo/public/audio/tunify_fur_elise.wav"
    sf.write(wav_path, mix, SR, subtype="PCM_24")
    print(f"Wrote {wav_path} ({DUR}s, peak={np.max(np.abs(mix)):.3f})")

    # --- Librosa Beat & Energy Analysis ---
    y, sr = librosa.load(wav_path, sr=None, mono=True)
    # Separate harmonic/percussive so beats reflect groove + crisp piano attacks
    y_harm, y_perc = librosa.effects.hpss(y)
    onset_env = librosa.onset.onset_strength(y=y_perc + 0.45 * y_harm, sr=sr)
    times = librosa.times_like(onset_env, sr=sr)
    rms = librosa.feature.rms(y=y, frame_length=2048, hop_length=512)[0]
    rms_times = librosa.times_like(rms, sr=sr, hop_length=512)

    # Extract 60fps per-frame energy curve for reactive waveform/turntable meters in Remotion!
    fps = 60
    n_frames = int(round(DUR * fps))
    frame_times = np.arange(n_frames) / fps
    rms_norm = rms / (np.max(rms) + 1e-9)
    onset_norm = onset_env / (np.max(onset_env) + 1e-9)
    frame_energy = np.interp(frame_times, rms_times, rms_norm).round(4).tolist()
    frame_onset = np.interp(frame_times, times, onset_norm).round(4).tolist()

    # Exact bar grid (1.000s per 3/8 bar from t=1.0s)
    bars = [round(float(b), 4) for b in range(1, 39)]
    # Detect real onset peaks with librosa
    onset_frames = librosa.onset.onset_detect(onset_envelope=onset_env, sr=sr, backtrack=True)
    onset_times = [round(float(t), 4) for t in librosa.frames_to_time(onset_frames, sr=sr)]

    # Band-limited kick energy at bars (40-160 Hz)
    kick_y = bp(y, 40, 160)
    kick_env = librosa.onset.onset_strength(y=kick_y, sr=sr)
    kick_times = librosa.times_like(kick_env, sr=sr)
    bar_kicks = []
    for b in bars:
        idx = int(np.argmin(np.abs(kick_times - b)))
        bar_kicks.append({"bar": int(b), "t": b, "strength": round(float(kick_env[idx] / (kick_env.max() + 1e-9)), 3)})

    beat_data = {
        "track": "Beethoven - Für Elise (Tunify Studio Felt & Sub Arrangement)",
        "duration": DUR,
        "fps": fps,
        "barSec": 1.0,
        "sixteenthSec": round(SIX, 6),
        "bars": bars,
        "onsets": onset_times[:160],
        "barKicks": bar_kicks,
        "frameEnergy": frame_energy,
        "frameOnset": frame_onset,
    }
    out_json = "apps/promo/src/analysis/beat_data.json"
    with open(out_json, "w", encoding="utf-8") as f:
        json.dump(beat_data, f)
    print(f"Wrote {out_json} (bars={len(bars)}, onsets={len(onset_times)}, frames={n_frames})")


if __name__ == "__main__":
    main()
