import beatData from "./analysis/beat_data.json";

export const FPS = 60;
export const WIDTH = 1920;
export const HEIGHT = 1080;
export const TOTAL_SECONDS = 24.0;
export const TOTAL_FRAMES = Math.round(TOTAL_SECONDS * FPS); // 1440

export const secToFrame = (sec: number) => Math.round(sec * FPS);

/**
 * Fast-paced 24.0s timeline locked to tunify_fur_elise_24s.wav:
 *   0.00s -> 3.00s   : Hook + Paper-cut peel ("Tired of ads interrupting?")
 *   3.00s -> 8.50s   : Search pill + cursor Play click -> YouTube Zero Ads (with 3-layer parallax)
 *   8.50s -> 14.00s  : Ink-bleed reveal -> Synced lyrics & Intros skipped (with parallax glide)
 *   14.00s -> 19.50s : Offline + Zero tracking + Minimal Desktop & Phone
 *   19.50s -> 24.00s : Lockup Finale ("tunify — Play any music. Zero ads.")
 */
export const SHOTS = {
  s1_hook: { from: secToFrame(0.0), to: secToFrame(3.0) },
  s2_search: { from: secToFrame(3.0), to: secToFrame(8.5) },
  s3_perks: { from: secToFrame(8.5), to: secToFrame(14.0) },
  s4_freedom: { from: secToFrame(14.0), to: secToFrame(19.5) },
  s5_finale: { from: secToFrame(19.5), to: TOTAL_FRAMES },
} as const;

export function getFrameEnergy(frame: number): number {
  const arr = beatData.frameEnergy;
  if (!arr || arr.length === 0) return 0;
  const idx = Math.max(0, Math.min(arr.length - 1, Math.round(frame)));
  return arr[idx] ?? 0;
}

export function getFrameOnset(frame: number): number {
  const arr = beatData.frameOnset;
  if (!arr || arr.length === 0) return 0;
  const idx = Math.max(0, Math.min(arr.length - 1, Math.round(frame)));
  return arr[idx] ?? 0;
}
