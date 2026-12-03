import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AudioLevel, PlaybackState } from "@tunify/shared-types";
import { tunifyApi } from "./api";
import { formatArtists } from "./format";

export interface MobileAudioDirective {
  action: "load" | "play" | "pause" | "stop" | "seek" | "volume";
  url?: string;
  volume?: number;
  position_secs?: number;
}

export interface MobileAudioController {
  syncMetadata: (state: PlaybackState) => void;
  destroy: () => void;
}

export function createMobileAudioController(options: {
  onPlaybackSync: (next: PlaybackState) => void;
  onAudioLevel: (lvl: AudioLevel) => void;
  onEndedNext: () => void;
  onPrevious: () => void;
  onSeek: (secs: number) => void;
  onTogglePlayPause: () => void;
}): MobileAudioController {
  const audio = new Audio();
  audio.preload = "auto";
  audio.crossOrigin = "anonymous";

  let audioCtx: AudioContext | null = null;
  let analyser: AnalyserNode | null = null;
  let freqData: Uint8Array<ArrayBuffer> | null = null;
  let rafId: number | null = null;
  let unlisten: UnlistenFn | null = null;
  let lastSyncMs = 0;
  let endedSentForSrc = "";

  function ensureAnalyser() {
    if (analyser || typeof AudioContext === "undefined") return;
    try {
      const ctx = new AudioContext();
      const source = ctx.createMediaElementSource(audio);
      const node = ctx.createAnalyser();
      node.fftSize = 128;
      source.connect(node);
      node.connect(ctx.destination);
      audioCtx = ctx;
      analyser = node;
      freqData = new Uint8Array(new ArrayBuffer(node.frequencyBinCount));
    } catch {
      // Fallback gracefully if Web Audio is unavailable on device WebView.
    }
  }

  function startMeter() {
    if (rafId !== null || !analyser || !freqData) return;
    const step = () => {
      if (!analyser || !freqData || audio.paused) {
        rafId = null;
        options.onAudioLevel({ level: 0, bass: 0, peak: 0 });
        return;
      }
      analyser.getByteFrequencyData(freqData);
      let sum = 0;
      let bassSum = 0;
      let peak = 0;
      const bassBins = Math.min(8, freqData.length);
      for (let i = 0; i < freqData.length; i++) {
        const norm = freqData[i] / 255;
        sum += norm;
        if (i < bassBins) bassSum += norm;
        if (norm > peak) peak = norm;
      }
      options.onAudioLevel({
        level: Math.min(1, (sum / freqData.length) * 1.8),
        bass: Math.min(1, (bassSum / Math.max(1, bassBins)) * 1.4),
        peak,
      });
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
  }

  function pushSync(ended: boolean) {
    const pos = Number.isFinite(audio.currentTime) ? audio.currentTime : undefined;
    const dur =
      Number.isFinite(audio.duration) && audio.duration > 0 ? audio.duration : undefined;
    void tunifyApi
      .mobileSyncAudio(pos, dur, ended)
      .then((next) => {
        options.onPlaybackSync(next);
      })
      .catch(() => {});
  }

  audio.addEventListener("loadedmetadata", () => {
    pushSync(false);
  });

  audio.addEventListener("timeupdate", () => {
    const now = performance.now();
    if (now - lastSyncMs >= 1000) {
      lastSyncMs = now;
      pushSync(false);
    }
  });

  audio.addEventListener("play", () => {
    void audioCtx?.resume();
    startMeter();
  });

  audio.addEventListener("pause", () => {
    options.onAudioLevel({ level: 0, bass: 0, peak: 0 });
  });

  audio.addEventListener("ended", () => {
    if (endedSentForSrc === audio.src) return;
    endedSentForSrc = audio.src;
    options.onAudioLevel({ level: 0, bass: 0, peak: 0 });
    options.onEndedNext();
  });

  if (typeof navigator !== "undefined" && "mediaSession" in navigator) {
    try {
      navigator.mediaSession.setActionHandler("play", () => options.onTogglePlayPause());
      navigator.mediaSession.setActionHandler("pause", () => options.onTogglePlayPause());
      navigator.mediaSession.setActionHandler("nexttrack", () => options.onEndedNext());
      navigator.mediaSession.setActionHandler("previoustrack", () => options.onPrevious());
      navigator.mediaSession.setActionHandler("seekto", (details) => {
        if (typeof details.seekTime === "number") options.onSeek(details.seekTime);
      });
    } catch {
      // Ignore unsupported media session actions.
    }
  }

  void listen<MobileAudioDirective>("tunify://mobile-audio", (event) => {
    const d = event.payload;
    if (!d) return;
    if (d.action === "load" && d.url) {
      endedSentForSrc = "";
      ensureAnalyser();
      audio.src = d.url;
      if (typeof d.volume === "number") {
        audio.volume = Math.max(0, Math.min(1, d.volume));
      }
      void audioCtx?.resume();
      void audio.play().catch(() => {});
    } else if (d.action === "play") {
      void audioCtx?.resume();
      void audio.play().catch(() => {});
    } else if (d.action === "pause") {
      audio.pause();
    } else if (d.action === "stop") {
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
    } else if (d.action === "seek" && typeof d.position_secs === "number") {
      audio.currentTime = Math.max(0, d.position_secs);
    } else if (d.action === "volume" && typeof d.volume === "number") {
      audio.volume = Math.max(0, Math.min(1, d.volume));
    }
  }).then((fn) => {
    unlisten = fn;
  });

  return {
    syncMetadata(state: PlaybackState) {
      if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
      const track = state.current_track;
      if (!track) {
        navigator.mediaSession.metadata = null;
        return;
      }
      if (typeof MediaMetadata !== "undefined") {
        navigator.mediaSession.metadata = new MediaMetadata({
          title: track.title,
          artist: formatArtists(track.artists),
          album: track.album?.title ?? "Tunify",
          artwork: track.thumbnail_url
            ? [{ src: track.thumbnail_url, sizes: "512x512", type: "image/jpeg" }]
            : [],
        });
      }
      navigator.mediaSession.playbackState =
        state.status === "playing"
          ? "playing"
          : state.status === "paused"
            ? "paused"
            : "none";
    },
    destroy() {
      if (rafId !== null) cancelAnimationFrame(rafId);
      unlisten?.();
      audio.pause();
      audio.removeAttribute("src");
      void audioCtx?.close();
    },
  };
}
