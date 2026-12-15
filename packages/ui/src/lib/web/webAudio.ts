import type { AudioLevel, Track } from "@tunify/shared-types";

export interface WebAudioCallbacks {
  onPositionTick: (positionSecs: number, durationSecs: number) => void;
  onAudioLevel: (lvl: AudioLevel) => void;
  onEnded: () => void;
  onError: (message: string) => void;
  onPlayCommand: () => void;
  onPauseCommand: () => void;
  onNextCommand: () => void;
  onPrevCommand: () => void;
  onSeekCommand: (secs: number) => void;
}

interface MseSession {
  id: number;
  mediaSource: MediaSource;
  sourceBuffer: SourceBuffer | null;
  queue: Uint8Array[];
  endedRequested: boolean;
  aborted: boolean;
  startedPlayback: boolean;
  resumePosSecs?: number;
  drainResolvers: Array<() => void>;
}

export function canStreamMimeCodec(mimeCodec: string): boolean {
  if (typeof MediaSource === "undefined") return false;
  try {
    return MediaSource.isTypeSupported(mimeCodec);
  } catch {
    return false;
  }
}

export class WebAudioPlayer {
  private audio: HTMLAudioElement | null = null;
  private activeUrl: string | null = null;
  private audioCtx: AudioContext | null = null;
  private analyser: AnalyserNode | null = null;
  private sourceNode: MediaElementAudioSourceNode | null = null;
  private freqBins: Uint8Array<ArrayBuffer> | null = null;
  private levelRafId: number | null = null;
  private positionTimer: ReturnType<typeof setInterval> | null = null;
  private peakHold = 0;
  private mseSeq = 0;
  private mseSession: MseSession | null = null;

  constructor(private readonly callbacks: WebAudioCallbacks) {}

  private ensureAudioElement(): HTMLAudioElement {
    if (this.audio) return this.audio;
    const el = new Audio();
    el.preload = "auto";
    el.crossOrigin = "anonymous";

    el.addEventListener("ended", () => {
      this.stopMeter();
      this.callbacks.onEnded();
    });

    el.addEventListener("error", () => {
      if (!el.getAttribute("src")) return;
      this.stopMeter();
      const mediaErr = el.error;
      this.callbacks.onError(mediaErr?.message || "Browser failed to decode audio stream");
    });

    el.addEventListener("play", () => {
      this.startMeter();
      this.startPositionTicker();
      this.updateMediaSessionState("playing");
    });

    el.addEventListener("pause", () => {
      this.stopMeter();
      this.stopPositionTicker();
      this.updateMediaSessionState("paused");
    });

    this.registerMediaSessionHandlers();
    this.audio = el;
    return el;
  }

  private ensureAnalyser(el: HTMLAudioElement): void {
    if (typeof window === "undefined") return;
    const Ctx =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctx) return;

    if (!this.audioCtx) {
      this.audioCtx = new Ctx();
    }
    if (this.audioCtx.state === "suspended") {
      void this.audioCtx.resume().catch(() => {});
    }
    if (!this.sourceNode) {
      try {
        this.sourceNode = this.audioCtx.createMediaElementSource(el);
        this.analyser = this.audioCtx.createAnalyser();
        this.analyser.fftSize = 256;
        this.analyser.smoothingTimeConstant = 0.72;
        this.sourceNode.connect(this.analyser);
        this.analyser.connect(this.audioCtx.destination);
        this.freqBins = new Uint8Array(
          new ArrayBuffer(this.analyser.frequencyBinCount),
        );
      } catch {
        this.analyser = null;
      }
    }
  }

  private resetActiveMedia(): HTMLAudioElement {
    const el = this.ensureAudioElement();
    this.abortMseStream();
    this.stopMeter();
    this.stopPositionTicker();
    el.pause();
    if (this.activeUrl) {
      URL.revokeObjectURL(this.activeUrl);
      this.activeUrl = null;
    }
    return el;
  }

  startMseStream(
    mimeCodec: string,
    volume: number,
    durationHintSecs?: number,
    resumePosSecs?: number,
  ): boolean {
    if (!canStreamMimeCodec(mimeCodec)) return false;

    const el = this.resetActiveMedia();
    const ms = new MediaSource();
    const session: MseSession = {
      id: ++this.mseSeq,
      mediaSource: ms,
      sourceBuffer: null,
      queue: [],
      endedRequested: false,
      aborted: false,
      startedPlayback: false,
      resumePosSecs,
      drainResolvers: [],
    };
    this.mseSession = session;

    const url = URL.createObjectURL(ms);
    this.activeUrl = url;
    el.src = url;
    el.volume = Math.max(0, Math.min(1, volume));
    this.ensureAnalyser(el);

    ms.addEventListener(
      "sourceopen",
      () => {
        if (session.aborted || this.mseSession?.id !== session.id) return;
        try {
          if (durationHintSecs && Number.isFinite(durationHintSecs) && durationHintSecs > 0) {
            try {
              ms.duration = durationHintSecs;
            } catch {
              // ignore duration hint error before buffer init
            }
          }
          const sb = ms.addSourceBuffer(mimeCodec);
          session.sourceBuffer = sb;
          sb.mode = "segments";
          sb.addEventListener("updateend", () => this.pumpMseQueue(session));
          this.pumpMseQueue(session);
        } catch (err) {
          this.callbacks.onError(
            err instanceof Error ? err.message : "Failed to open MediaSource buffer",
          );
        }
      },
      { once: true },
    );

    el.load();
    return true;
  }

  appendMseChunk(chunk: Uint8Array): void {
    const session = this.mseSession;
    if (!session || session.aborted) return;
    session.queue.push(chunk);
    this.pumpMseQueue(session);
  }

  async finishMseStream(): Promise<void> {
    const session = this.mseSession;
    if (!session || session.aborted) return;
    session.endedRequested = true;
    this.pumpMseQueue(session);
    if (
      session.queue.length === 0 &&
      (!session.sourceBuffer || !session.sourceBuffer.updating)
    ) {
      return;
    }
    await new Promise<void>((resolve) => {
      session.drainResolvers.push(resolve);
    });
  }

  abortMseStream(): void {
    const session = this.mseSession;
    if (!session) return;
    session.aborted = true;
    session.queue.length = 0;
    for (const r of session.drainResolvers) r();
    session.drainResolvers.length = 0;
    if (session.mediaSource.readyState === "open") {
      try {
        session.mediaSource.endOfStream();
      } catch {
        // ignore
      }
    }
    this.mseSession = null;
  }

  private maybeStartMsePlayback(session: MseSession): void {
    if (session.startedPlayback || !this.audio) return;
    const buf = this.audio.buffered;
    if (buf.length > 0 && buf.end(0) > 0.05) {
      session.startedPlayback = true;
      if (session.resumePosSecs && session.resumePosSecs > 0) {
        this.audio.currentTime = session.resumePosSecs;
      }
      void this.audio.play().catch((err) => {
        this.callbacks.onError(err instanceof Error ? err.message : String(err));
      });
    }
  }

  private pumpMseQueue(session: MseSession): void {
    if (session.aborted || this.mseSession?.id !== session.id) return;
    const sb = session.sourceBuffer;
    const ms = session.mediaSource;
    if (!sb || ms.readyState !== "open" || sb.updating) return;

    this.maybeStartMsePlayback(session);

    const next = session.queue.shift();
    if (next) {
      try {
        const copy = new Uint8Array(new ArrayBuffer(next.byteLength));
        copy.set(next);
        sb.appendBuffer(copy);
      } catch (err) {
        this.callbacks.onError(err instanceof Error ? err.message : "MediaSource append failed");
      }
      return;
    }

    if (session.endedRequested) {
      if (ms.readyState === "open") {
        try {
          ms.endOfStream();
        } catch {
          // ignore
        }
      }
      for (const r of session.drainResolvers) r();
      session.drainResolvers.length = 0;
    }
  }

  async loadAndPlay(
    blob: Blob,
    volume: number,
    resumePosSecs?: number,
  ): Promise<number> {
    const el = this.resetActiveMedia();

    const url = URL.createObjectURL(blob);
    this.activeUrl = url;
    el.src = url;
    el.volume = Math.max(0, Math.min(1, volume));
    el.load();

    const durationSecs = await new Promise<number>((resolve, reject) => {
      const cleanup = () => {
        el.removeEventListener("loadedmetadata", onLoaded);
        el.removeEventListener("error", onErr);
      };
      const onLoaded = () => {
        cleanup();
        resolve(Number.isFinite(el.duration) ? el.duration : 0);
      };
      const onErr = () => {
        cleanup();
        reject(new Error(el.error?.message || "Failed to load audio metadata"));
      };
      el.addEventListener("loadedmetadata", onLoaded);
      el.addEventListener("error", onErr);
    });

    if (resumePosSecs && resumePosSecs > 0 && durationSecs > 0) {
      el.currentTime = Math.min(resumePosSecs, Math.max(0, durationSecs - 0.5));
    }

    this.ensureAnalyser(el);
    await el.play();
    return durationSecs;
  }

  play(): void {
    if (!this.audio) return;
    if (this.audioCtx?.state === "suspended") {
      void this.audioCtx.resume().catch(() => {});
    }
    void this.audio.play().catch((err) => {
      this.callbacks.onError(err instanceof Error ? err.message : String(err));
    });
  }

  pause(): void {
    this.audio?.pause();
  }

  stop(): void {
    this.abortMseStream();
    this.stopMeter();
    this.stopPositionTicker();
    if (this.audio) {
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
    }
    if (this.activeUrl) {
      URL.revokeObjectURL(this.activeUrl);
      this.activeUrl = null;
    }
    this.updateMediaSessionState("none");
  }

  seek(positionSecs: number): void {
    if (!this.audio) return;
    const dur = Number.isFinite(this.audio.duration) ? this.audio.duration : positionSecs;
    this.audio.currentTime = Math.max(0, Math.min(positionSecs, dur || positionSecs));
    this.callbacks.onPositionTick(this.audio.currentTime, dur);
  }

  setVolume(volume: number): void {
    if (!this.audio) return;
    this.audio.volume = Math.max(0, Math.min(1, volume));
  }

  syncMediaMetadata(track?: Track): void {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    if (!track) {
      navigator.mediaSession.metadata = null;
      return;
    }
    navigator.mediaSession.metadata = new MediaMetadata({
      title: track.title,
      artist: track.artists.map((a) => a.name).join(", "),
      album: track.album?.title ?? "Tunify Web",
      artwork: track.thumbnail_url
        ? [{ src: track.thumbnail_url, sizes: "512x512", type: "image/jpeg" }]
        : [],
    });
  }

  private updateMediaSessionState(state: MediaSessionPlaybackState): void {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    navigator.mediaSession.playbackState = state;
  }

  private registerMediaSessionHandlers(): void {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    const ms = navigator.mediaSession;
    const trySet = (action: MediaSessionAction, handler: MediaSessionActionHandler) => {
      try {
        ms.setActionHandler(action, handler);
      } catch {
        // unsupported action in current browser
      }
    };
    trySet("play", () => this.callbacks.onPlayCommand());
    trySet("pause", () => this.callbacks.onPauseCommand());
    trySet("previoustrack", () => this.callbacks.onPrevCommand());
    trySet("nexttrack", () => this.callbacks.onNextCommand());
    trySet("seekto", (details) => {
      if (typeof details.seekTime === "number") {
        this.callbacks.onSeekCommand(details.seekTime);
      }
    });
  }

  private startPositionTicker(): void {
    this.stopPositionTicker();
    this.positionTimer = setInterval(() => {
      if (!this.audio || this.audio.paused) return;
      const pos = this.audio.currentTime || 0;
      const dur = Number.isFinite(this.audio.duration) ? this.audio.duration : 0;
      this.callbacks.onPositionTick(pos, dur);
    }, 250);
  }

  private stopPositionTicker(): void {
    if (this.positionTimer !== null) {
      clearInterval(this.positionTimer);
      this.positionTimer = null;
    }
  }

  private startMeter(): void {
    if (this.levelRafId !== null) return;
    const tick = () => {
      if (!this.audio || this.audio.paused) {
        this.levelRafId = null;
        return;
      }
      if (this.analyser && this.freqBins) {
        this.analyser.getByteFrequencyData(this.freqBins);
        const len = this.freqBins.length;
        let sum = 0;
        let bassSum = 0;
        const bassCount = Math.max(1, Math.floor(len * 0.14));
        let maxVal = 0;
        for (let i = 0; i < len; i++) {
          const v = this.freqBins[i] / 255;
          sum += v;
          if (i < bassCount) bassSum += v;
          if (v > maxVal) maxVal = v;
        }
        const level = Math.min(1, (sum / len) * 1.8);
        const bass = Math.min(1, (bassSum / bassCount) * 1.5);
        this.peakHold = Math.max(maxVal, this.peakHold * 0.94);
        this.callbacks.onAudioLevel({
          level,
          bass,
          peak: Math.min(1, this.peakHold),
        });
      }
      this.levelRafId = requestAnimationFrame(tick);
    };
    this.levelRafId = requestAnimationFrame(tick);
  }

  private stopMeter(): void {
    if (this.levelRafId !== null) {
      cancelAnimationFrame(this.levelRafId);
      this.levelRafId = null;
    }
    this.peakHold = 0;
    this.callbacks.onAudioLevel({ level: 0, bass: 0, peak: 0 });
  }
}
