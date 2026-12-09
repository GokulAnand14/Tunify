import { addPluginListener, invoke, type PluginListener } from "@tauri-apps/api/core";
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

interface NativeAudioState {
  status: "idle" | "loading" | "playing" | "ended" | "error";
  currentTime: number;
  duration: number;
  isPlaying: boolean;
  buffering: boolean;
  rate: number;
  error?: string;
}

const NATIVE_PLUGIN = "native-audio";

export function createMobileAudioController(options: {
  onPlaybackSync: (next: PlaybackState) => void;
  onAudioLevel: (lvl: AudioLevel) => void;
  onEndedNext: () => void;
  onPrevious: () => void;
  onSeek: (secs: number) => void;
  onTogglePlayPause: () => void;
  onError?: (trackId: string, message: string) => void;
}): MobileAudioController {
  let destroyed = false;
  let useNative = false;
  let nativePluginListener: PluginListener | null = null;
  let unlistenDirective: UnlistenFn | null = null;
  let lastSyncMs = 0;
  let lastSyncedDuration = 0;
  let loadSeq = 0;
  let activeLoadSeq = 0;
  let sawActiveForLoad = false;
  let endedSentForSeq = 0;
  let errorSentForSeq = 0;
  let currentTrackId = "";
  let currentMeta = {
    title: "Tunify",
    artist: "",
    artworkUrl: undefined as string | undefined,
  };
  let pulseTimer: ReturnType<typeof setInterval> | null = null;
  let pulsePhase = 0;

  // Fallback HTMLAudioElement used only if native-audio plugin is unavailable.
  const fallbackAudio = new Audio();
  fallbackAudio.preload = "auto";
  let fallbackEndedSrc = "";

  function startPulse() {
    if (pulseTimer !== null) return;
    pulseTimer = setInterval(() => {
      pulsePhase += 0.32;
      const wave = 0.5 + 0.5 * Math.sin(pulsePhase);
      const sub = 0.5 + 0.5 * Math.sin(pulsePhase * 1.9 + 0.8);
      options.onAudioLevel({
        level: 0.24 + wave * 0.22,
        bass: 0.22 + sub * 0.34,
        peak: 0.28 + wave * 0.26,
      });
    }, 66);
  }

  function stopPulse() {
    if (pulseTimer !== null) {
      clearInterval(pulseTimer);
      pulseTimer = null;
    }
    options.onAudioLevel({ level: 0, bass: 0, peak: 0 });
  }

  function pushSync(pos?: number, dur?: number) {
    void tunifyApi
      .mobileSyncAudio(pos, dur, false)
      .then((next) => {
        if (!destroyed) options.onPlaybackSync(next);
      })
      .catch(() => {});
  }

  function handleNativeState(state: NativeAudioState) {
    if (destroyed) return;

    if (state.isPlaying || state.buffering || state.status === "playing" || state.status === "loading") {
      sawActiveForLoad = true;
    }

    if (state.isPlaying) {
      startPulse();
    } else {
      stopPulse();
    }

    const pos = Number.isFinite(state.currentTime) && state.currentTime >= 0 ? state.currentTime : undefined;
    const dur = Number.isFinite(state.duration) && state.duration > 0 ? state.duration : undefined;
    const now = performance.now();
    const durChanged = dur !== undefined && Math.abs(dur - lastSyncedDuration) > 1;
    if (durChanged || (state.isPlaying && now - lastSyncMs >= 1000)) {
      lastSyncMs = now;
      if (dur !== undefined) lastSyncedDuration = dur;
      pushSync(pos, dur);
    }

    if (state.status === "ended" && sawActiveForLoad && activeLoadSeq > 0 && endedSentForSeq !== activeLoadSeq) {
      endedSentForSeq = activeLoadSeq;
      stopPulse();
      options.onEndedNext();
    }

    if (state.status === "error" && state.error && activeLoadSeq > 0 && errorSentForSeq !== activeLoadSeq) {
      errorSentForSeq = activeLoadSeq;
      stopPulse();
      if (currentTrackId) {
        options.onError?.(currentTrackId, state.error);
      }
    }
  }

  const nativeReadyPromise: Promise<boolean> = (async () => {
    try {
      await invoke(`plugin:${NATIVE_PLUGIN}|initialize`);
      if (destroyed) return false;
      nativePluginListener = await addPluginListener<NativeAudioState>(
        NATIVE_PLUGIN,
        "native_audio_state",
        handleNativeState,
      );
      useNative = true;
      return true;
    } catch {
      useNative = false;
      return false;
    }
  })();

  // Fallback <audio> listeners when native plugin isn't present.
  fallbackAudio.addEventListener("loadedmetadata", () => {
    if (useNative) return;
    const pos = Number.isFinite(fallbackAudio.currentTime) ? fallbackAudio.currentTime : undefined;
    const dur = Number.isFinite(fallbackAudio.duration) && fallbackAudio.duration > 0 ? fallbackAudio.duration : undefined;
    pushSync(pos, dur);
  });

  fallbackAudio.addEventListener("timeupdate", () => {
    if (useNative) return;
    const now = performance.now();
    if (now - lastSyncMs >= 1000) {
      lastSyncMs = now;
      const pos = Number.isFinite(fallbackAudio.currentTime) ? fallbackAudio.currentTime : undefined;
      const dur = Number.isFinite(fallbackAudio.duration) && fallbackAudio.duration > 0 ? fallbackAudio.duration : undefined;
      pushSync(pos, dur);
    }
  });

  fallbackAudio.addEventListener("play", () => {
    if (!useNative) startPulse();
  });

  fallbackAudio.addEventListener("pause", () => {
    if (!useNative) stopPulse();
  });

  fallbackAudio.addEventListener("ended", () => {
    if (useNative || fallbackEndedSrc === fallbackAudio.src) return;
    fallbackEndedSrc = fallbackAudio.src;
    stopPulse();
    options.onEndedNext();
  });

  fallbackAudio.addEventListener("error", () => {
    if (useNative || !fallbackAudio.getAttribute("src")) return;
    stopPulse();
    const code = fallbackAudio.error?.code;
    const msg =
      code === 4
        ? "Audio format or stream source is not supported on this device"
        : code === 2
          ? "Network error while streaming audio"
          : fallbackAudio.error?.message || "Failed to play audio stream";
    if (currentTrackId) options.onError?.(currentTrackId, msg);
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

  async function runDirective(d: MobileAudioDirective) {
    const nativeAvailable = await nativeReadyPromise;
    if (destroyed) return;

    if (nativeAvailable) {
      try {
        if (d.action === "load" && d.url) {
          const seq = ++loadSeq;
          activeLoadSeq = seq;
          sawActiveForLoad = false;
          lastSyncedDuration = 0;
          await invoke(`plugin:${NATIVE_PLUGIN}|set_source`, {
            src: d.url,
            title: currentMeta.title,
            artist: currentMeta.artist || undefined,
            artworkUrl: currentMeta.artworkUrl,
          });
          if (destroyed || seq !== loadSeq) return;
          await invoke(`plugin:${NATIVE_PLUGIN}|play`);
        } else if (d.action === "play") {
          await invoke(`plugin:${NATIVE_PLUGIN}|play`);
        } else if (d.action === "pause" || d.action === "stop") {
          stopPulse();
          await invoke(`plugin:${NATIVE_PLUGIN}|pause`);
        } else if (d.action === "seek" && typeof d.position_secs === "number") {
          await invoke(`plugin:${NATIVE_PLUGIN}|seek_to`, {
            position: Math.max(0, d.position_secs),
          });
        }
        return;
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        if (currentTrackId) options.onError?.(currentTrackId, msg);
        return;
      }
    }

    if (d.action === "load" && d.url) {
      fallbackEndedSrc = "";
      fallbackAudio.src = d.url;
      fallbackAudio.load();
      if (typeof d.volume === "number") {
        fallbackAudio.volume = Math.max(0, Math.min(1, d.volume));
      }
      void fallbackAudio.play().catch((err) => {
        if (err instanceof DOMException && err.name === "AbortError") return;
        const msg = err instanceof Error ? err.message : String(err);
        if (currentTrackId) options.onError?.(currentTrackId, msg);
      });
    } else if (d.action === "play") {
      void fallbackAudio.play().catch((err) => {
        if (err instanceof DOMException && err.name === "AbortError") return;
        const msg = err instanceof Error ? err.message : String(err);
        if (currentTrackId) options.onError?.(currentTrackId, msg);
      });
    } else if (d.action === "pause") {
      fallbackAudio.pause();
    } else if (d.action === "stop") {
      fallbackAudio.pause();
      fallbackAudio.removeAttribute("src");
      fallbackAudio.load();
    } else if (d.action === "seek" && typeof d.position_secs === "number") {
      fallbackAudio.currentTime = Math.max(0, d.position_secs);
    } else if (d.action === "volume" && typeof d.volume === "number") {
      fallbackAudio.volume = Math.max(0, Math.min(1, d.volume));
    }
  }

  void listen<MobileAudioDirective>("tunify://mobile-audio", (event) => {
    if (event.payload) void runDirective(event.payload);
  }).then((fn) => {
    unlistenDirective = fn;
  });

  return {
    syncMetadata(state: PlaybackState) {
      const track = state.current_track;
      currentTrackId = track?.id ?? "";
      if (track) {
        currentMeta = {
          title: track.title,
          artist: formatArtists(track.artists),
          artworkUrl: track.thumbnail_url ?? undefined,
        };
      }
      if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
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
      destroyed = true;
      stopPulse();
      unlistenDirective?.();
      void nativePluginListener?.unregister();
      if (useNative) {
        void invoke(`plugin:${NATIVE_PLUGIN}|pause`).catch(() => {});
      }
      fallbackAudio.pause();
      fallbackAudio.removeAttribute("src");
    },
  };
}
