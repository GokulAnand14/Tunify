"""
Synthesizes the crisp 24.0s fast-paced Tunify promo soundtrack:
- Beethoven's Für Elise (WoO 59) A-section + bright B-section + final A-minor chord
- 0.00s -> 3.00s: Needle drop + intimate solo felt piano hook
- 3.00s -> 21.50s: Modern 12/8 sub-bass + kick/rim/shaker groove
- 21.50s -> 24.00s: Final A-minor chord ring-out hold
- Cursor click / ink-bleed / paper-cut / skip foley aligned to exact scene timestamps
"""
import json
import os
import sys
import numpy as np
import soundfile as sf
import librosa

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from generate_audio import (
    SR, RNG, SIX, add_stereo, felt_piano_note, midi, room_reverb,
    synth_kick, synth_rim_snare, synth_shaker, synth_sub_bass,
    vinyl_crackle_bed, needle_drop_sfx, switch_click_sfx, whoosh_sfx, bp,
)

DUR = 24.0


def build_24s_fur_elise():
    ev = []

    def add_a(t0: float, bars_4: bool = False, vel_scale: float = 1.0):
        mel = [
            (0, "E5", SIX * 0.95, 0.65), (1, "D#5", SIX * 0.95, 0.60),
            (2, "E5", SIX * 0.95, 0.70), (3, "D#5", SIX * 0.95, 0.62), (4, "E5", SIX * 0.95, 0.69),
            (5, "B4", SIX * 0.95, 0.64), (6, "D5", SIX * 0.95, 0.68), (7, "C5", SIX * 0.95, 0.64),
            (8, "A4", SIX * 2.1, 0.74), (11, "C4", SIX * 0.95, 0.56), (12, "E4", SIX * 0.95, 0.60), (13, "A4", SIX * 0.95, 0.68),
            (14, "B4", SIX * 2.1, 0.72),
        ]
        lh = [
            (8, "A2", SIX * 5.0, 0.58), (9, "E3", SIX * 3.5, 0.48), (10, "A3", SIX * 2.5, 0.50),
            (14, "E2", SIX * 5.0, 0.58), (15, "E3", SIX * 3.5, 0.48), (16, "G#3", SIX * 2.5, 0.50),
        ]
        if not bars_4:
            mel += [
                (17, "E4", SIX * 0.95, 0.58), (18, "G#4", SIX * 0.95, 0.62), (19, "B4", SIX * 0.95, 0.70),
                (20, "C5", SIX * 2.1, 0.76), (23, "E4", SIX * 0.95, 0.58),
                (24, "E5", SIX * 0.95, 0.68), (25, "D#5", SIX * 0.95, 0.62),
                (26, "E5", SIX * 0.95, 0.72), (27, "D#5", SIX * 0.95, 0.64), (28, "E5", SIX * 0.95, 0.70),
                (29, "B4", SIX * 0.95, 0.64), (30, "D5", SIX * 0.95, 0.69), (31, "C5", SIX * 0.95, 0.65),
                (32, "A4", SIX * 2.1, 0.75), (35, "C4", SIX * 0.95, 0.58), (36, "E4", SIX * 0.95, 0.62), (37, "A4", SIX * 0.95, 0.70),
                (38, "B4", SIX * 2.1, 0.72), (41, "E4", SIX * 0.95, 0.60), (42, "C5", SIX * 0.95, 0.70), (43, "B4", SIX * 0.95, 0.67),
                (44, "A4", SIX * 2.6, 0.78),
            ]
            lh += [
                (20, "A2", SIX * 5.0, 0.60), (21, "E3", SIX * 3.5, 0.48), (22, "A3", SIX * 2.5, 0.50),
                (32, "A2", SIX * 5.0, 0.60), (33, "E3", SIX * 3.5, 0.48), (34, "A3", SIX * 2.5, 0.50),
                (38, "E2", SIX * 5.0, 0.60), (39, "E3", SIX * 3.5, 0.48), (40, "G#3", SIX * 2.5, 0.50),
                (44, "A2", SIX * 4.5, 0.64), (45, "E3", SIX * 3.5, 0.52), (46, "A3", SIX * 3.0, 0.54),
            ]
        for step, pitch, d, v in mel + lh:
            ev.append((t0 + step * SIX, pitch, d, min(0.95, v * vel_scale), True))

    def add_b(t0: float, vel_scale: float = 1.0):
        mel = [
            (0, "B4", SIX * 0.95, 0.64), (1, "C5", SIX * 0.95, 0.68), (2, "D5", SIX * 0.95, 0.70),
            (3, "C5", SIX * 2.8, 0.78), (6, "G4", SIX * 0.95, 0.60),
            (7, "F5", SIX * 0.95, 0.78), (8, "E5", SIX * 0.95, 0.72), (9, "D5", SIX * 0.95, 0.68),
            (10, "B4", SIX * 2.8, 0.74), (13, "F4", SIX * 0.95, 0.58),
            (14, "E5", SIX * 0.95, 0.76), (15, "D5", SIX * 0.95, 0.70), (16, "C5", SIX * 0.95, 0.68),
            (17, "A4", SIX * 2.8, 0.72), (20, "E4", SIX * 0.95, 0.58),
            (21, "D5", SIX * 0.95, 0.74), (22, "C5", SIX * 0.95, 0.68), (23, "B4", SIX * 0.95, 0.66),
            (24, "E4", SIX * 1.5, 0.66), (26, "E5", SIX * 1.8, 0.76),
            (28, "E5", SIX * 0.95, 0.72), (29, "D#5", SIX * 0.95, 0.66), (30, "E5", SIX * 0.95, 0.72),
            (31, "D#5", SIX * 0.95, 0.66), (32, "E5", SIX * 0.95, 0.72),
        ]
        lh = [
            (3, "C3", SIX * 4.5, 0.60), (4, "G3", SIX * 3.5, 0.48), (5, "C4", SIX * 3.0, 0.50),
            (10, "G2", SIX * 4.5, 0.60), (11, "G3", SIX * 3.5, 0.48), (12, "B3", SIX * 3.0, 0.50),
            (17, "A2", SIX * 4.5, 0.60), (18, "E3", SIX * 3.5, 0.48), (19, "A3", SIX * 3.0, 0.50),
            (24, "E2", SIX * 5.0, 0.62), (26, "E3", SIX * 4.0, 0.52),
        ]
        for step, pitch, d, v in mel + lh:
            ev.append((t0 + step * SIX, pitch, d, min(0.95, v * vel_scale), True))

    # 0.35s -> 3.00s: Solo hook (lands on B4/E4 right as paper-cut opens into beat drop!)
    add_a(0.35, bars_4=True, vel_scale=0.92)
    # 3.00s -> 11.00s: Beat drop + A-section
    add_a(3.00, bars_4=False, vel_scale=1.02)
    # 11.00s -> 16.50s: Bright B-section lift
    add_b(11.00, vel_scale=1.06)
    # 16.50s -> 21.50s: Final A-motif sprint
    add_a(16.50, bars_4=True, vel_scale=1.08)
    ev.append((19.50, "E5", SIX * 0.95, 0.74, True))
    ev.append((19.67, "D#5", SIX * 0.95, 0.68, True))
    ev.append((19.83, "E5", SIX * 0.95, 0.76, True))
    ev.append((20.00, "B4", SIX * 0.95, 0.70, True))
    ev.append((20.17, "D5", SIX * 0.95, 0.74, True))
    ev.append((20.33, "C5", SIX * 0.95, 0.70, True))
    ev.append((20.50, "A4", SIX * 2.0, 0.78, True))
    ev.append((20.83, "C4", SIX * 0.95, 0.64, True))
    ev.append((21.00, "E4", SIX * 0.95, 0.70, True))
    ev.append((21.17, "B4", SIX * 0.95, 0.76, True))
    # 21.33s: Final resolving A-minor chord rings cleanly to 24.0s
    for pitch, v in [("A2", 0.75), ("E3", 0.65), ("A3", 0.70), ("C4", 0.66), ("E4", 0.70), ("A4", 0.82)]:
        ev.append((21.333, pitch, 2.5, v, True))
    return ev


def main():
    os.makedirs("apps/promo/public/audio", exist_ok=True)
    os.makedirs("apps/promo/src/analysis", exist_ok=True)

    piano_buf = np.zeros((int(DUR * SR), 2), dtype=np.float32)
    for t_sec, pitch, d, vel, pedal in build_24s_fur_elise():
        note = felt_piano_note(pitch, d, vel, pedal=pedal)
        pan = float(np.clip((midi(pitch) - 60) / 30.0, -0.55, 0.55))
        add_stereo(piano_buf, note, t_sec, gain=0.46, pan=pan)
    piano_buf = room_reverb(piano_buf, rt60=1.45, wet=0.22)

    groove_buf = np.zeros((int(DUR * SR), 2), dtype=np.float32)
    kick = synth_kick(0.95)
    rim = synth_rim_snare(0.58)
    shaker = synth_shaker(0.28)

    for bar in range(3, 21):
        t_bar = float(bar)
        if bar == 10:  # 1-bar breath before B-section ink bleed
            continue
        add_stereo(groove_buf, kick, t_bar, gain=0.70, pan=0.0)
        if bar % 2 == 1:
            add_stereo(groove_buf, kick, t_bar + 2.0 / 3.0, gain=0.45, pan=0.0)
        add_stereo(groove_buf, rim, t_bar + 1.0 / 3.0, gain=0.44, pan=0.14)
        for sub in range(6):
            add_stereo(groove_buf, shaker, t_bar + sub * SIX, gain=0.22 if sub % 2 == 0 else 0.12, pan=-0.18)

    sub_prog = [
        (3.00, "A1", 2.0), (5.00, "E2", 1.0), (6.00, "A1", 2.0), (8.00, "E2", 1.0), (9.00, "A1", 1.8),
        (11.33, "C2", 1.33), (12.67, "G1", 1.33), (14.00, "A1", 1.33), (15.33, "E2", 1.17),
        (16.50, "A1", 2.0), (18.50, "E2", 1.5), (20.00, "A1", 1.3), (21.33, "A1", 2.4),
    ]
    for t_s, pitch, d in sub_prog:
        add_stereo(groove_buf, synth_sub_bass(pitch, d, 0.56), t_s, gain=0.44, pan=0.0)

    fx_buf = vinyl_crackle_bed(DUR)
    add_stereo(fx_buf, needle_drop_sfx(), 0.15, gain=0.55, pan=-0.08)
    # Tactile cursor click foley aligned to visual clicks!
    for t_c, p in [(1.60, 1.05), (3.40, 0.95), (5.00, 1.15), (9.20, 1.0), (11.50, 1.1), (14.60, 1.05), (21.33, 0.9)]:
        add_stereo(fx_buf, switch_click_sfx(p), t_c, gain=0.45, pan=0.04)
    for t_w in [2.78, 8.28, 13.78, 19.28]:
        add_stereo(fx_buf, whoosh_sfx(0.28), t_w, gain=0.38, pan=0.0)

    mix = piano_buf + groove_buf + fx_buf
    fade_n = int(0.9 * SR)
    mix[-fade_n:] *= np.linspace(1.0, 0.0, fade_n, dtype=np.float32)[:, None]
    peak = np.max(np.abs(mix))
    if peak > 0.01:
        mix = np.tanh(mix / (peak * 0.95)) * 0.92

    wav_path = "apps/promo/public/audio/tunify_fur_elise_24s.wav"
    sf.write(wav_path, mix, SR, subtype="PCM_24")
    print(f"Wrote {wav_path} ({DUR}s, peak={np.max(np.abs(mix)):.3f})")

    y, sr = librosa.load(wav_path, sr=None, mono=True)
    y_harm, y_perc = librosa.effects.hpss(y)
    onset_env = librosa.onset.onset_strength(y=y_perc + 0.45 * y_harm, sr=sr)
    times = librosa.times_like(onset_env, sr=sr)
    rms = librosa.feature.rms(y=y, frame_length=2048, hop_length=512)[0]
    rms_times = librosa.times_like(rms, sr=sr, hop_length=512)

    fps = 60
    n_frames = int(round(DUR * fps))
    frame_times = np.arange(n_frames) / fps
    frame_energy = np.interp(frame_times, rms_times, rms / (np.max(rms) + 1e-9)).round(4).tolist()
    frame_onset = np.interp(frame_times, times, onset_env / (np.max(onset_env) + 1e-9)).round(4).tolist()

    beat_data = {
        "track": "Beethoven - Für Elise (Tunify 24s Fast Cut)",
        "duration": DUR,
        "fps": fps,
        "frameEnergy": frame_energy,
        "frameOnset": frame_onset,
    }
    with open("apps/promo/src/analysis/beat_data.json", "w", encoding="utf-8") as f:
        json.dump(beat_data, f)
    print(f"Updated beat_data.json ({n_frames} frames)")


if __name__ == "__main__":
    main()
