import type { AudioLevel } from "@tunify/shared-types";

interface YtPlayerInstance {
  loadVideoById(opts: { videoId: string; startSeconds?: number }): void;
  playVideo(): void;
  pauseVideo(): void;
  stopVideo(): void;
  seekTo(seconds: number, allowSeekAhead: boolean): void;
  setVolume(volume: number): void;
  getCurrentTime(): number;
  getDuration(): number;
  destroy(): void;
}

interface YtNamespace {
  Player: new (
    el: HTMLElement | string,
    opts: {
      height?: string | number;
      width?: string | number;
      videoId?: string;
      playerVars?: Record<string, string | number>;
      events?: {
        onReady?: (ev: { target: YtPlayerInstance }) => void;
        onStateChange?: (ev: { data: number; target: YtPlayerInstance }) => void;
        onError?: (ev: { data: number }) => void;
      };
    },
  ) => YtPlayerInstance;
  PlayerState?: {
    ENDED: number;
    PLAYING: number;
    PAUSED: number;
    BUFFERING: number;
  };
}

declare global {
  interface Window {
    YT?: YtNamespace;
    onYouTubeIframeAPIReady?: () => void;
  }
}

export interface YtIframeCallbacks {
  onPlaying: (durationSecs: number) => void;
  onPaused: () => void;
  onPositionTick: (positionSecs: number, durationSecs: number) => void;
  onAudioLevel: (lvl: AudioLevel) => void;
  onEnded: () => void;
  onError: (message: string) => void;
}

let apiLoadPromise: Promise<YtNamespace> | null = null;

function loadYtIframeApi(): Promise<YtNamespace> {
  if (typeof window === "undefined") {
    return Promise.reject(new Error("YouTube IFrame API requires a browser"));
  }
  if (window.YT?.Player) {
    return Promise.resolve(window.YT);
  }
  if (apiLoadPromise) return apiLoadPromise;

  apiLoadPromise = new Promise<YtNamespace>((resolve, reject) => {
    const timeout = setTimeout(() => {
      apiLoadPromise = null;
      reject(new Error("Timed out loading YouTube IFrame API"));
    }, 12_000);

    const prevReady = window.onYouTubeIframeAPIReady;
    window.onYouTubeIframeAPIReady = () => {
      clearTimeout(timeout);
      prevReady?.();
      if (window.YT?.Player) {
        resolve(window.YT);
      } else {
        apiLoadPromise = null;
        reject(new Error("YouTube IFrame API failed to initialize"));
      }
    };

    if (!document.querySelector('script[src="https://www.youtube.com/iframe_api"]')) {
      const script = document.createElement("script");
      script.src = "https://www.youtube.com/iframe_api";
      script.async = true;
      script.onerror = () => {
        clearTimeout(timeout);
        apiLoadPromise = null;
        reject(new Error("Failed to load YouTube IFrame API script"));
      };
      document.head.appendChild(script);
    }
  });

  return apiLoadPromise;
}

function mapYtError(code: number): string {
  if (code === 101 || code === 150) {
    return "This track restricts web embeds. Download the Tunify app for unlimited playback.";
  }
  if (code === 100) {
    return "Track is unavailable or removed on YouTube.";
  }
  if (code === 2) {
    return "Invalid YouTube track ID.";
  }
  return `YouTube embed player error (${code})`;
}

export class WebYtIframePlayer {
  private player: YtPlayerInstance | null = null;
  private containerEl: HTMLDivElement | null = null;
  private readyPromise: Promise<YtPlayerInstance> | null = null;
  private active = false;
  private playing = false;
  private positionTimer: ReturnType<typeof setInterval> | null = null;
  private levelTimer: ReturnType<typeof setInterval> | null = null;
  private pendingStartResolve: ((dur: number) => void) | null = null;
  private pendingStartReject: ((err: Error) => void) | null = null;
  private phase = 0;

  constructor(private readonly callbacks: YtIframeCallbacks) {}

  isActive(): boolean {
    return this.active;
  }

  private ensurePlayer(): Promise<YtPlayerInstance> {
    if (this.player && this.readyPromise) return this.readyPromise;
    if (this.readyPromise) return this.readyPromise;

    this.readyPromise = loadYtIframeApi().then(
      (YT) =>
        new Promise<YtPlayerInstance>((resolve, reject) => {
          if (!this.containerEl) {
            const div = document.createElement("div");
            div.id = "tunify-yt-iframe-host";
            div.setAttribute("aria-hidden", "true");
            div.style.cssText =
              "position:fixed;left:-9999px;top:-9999px;width:1px;height:1px;opacity:0;pointer-events:none;overflow:hidden;";
            const inner = document.createElement("div");
            div.appendChild(inner);
            document.body.appendChild(div);
            this.containerEl = div;
          }
          const target = this.containerEl.firstElementChild as HTMLElement;
          const timeout = setTimeout(() => {
            this.readyPromise = null;
            reject(new Error("YouTube embed player timed out initializing"));
          }, 12_000);

          new YT.Player(target, {
            height: "1",
            width: "1",
            playerVars: {
              autoplay: 1,
              controls: 0,
              disablekb: 1,
              fs: 0,
              playsinline: 1,
              rel: 0,
              origin: window.location.origin,
            },
            events: {
              onReady: (ev) => {
                clearTimeout(timeout);
                this.player = ev.target;
                resolve(ev.target);
              },
              onStateChange: (ev) => {
                if (!this.active) return;
                const state = ev.data;
                if (state === 1) {
                  this.playing = true;
                  const dur = ev.target.getDuration() || 0;
                  this.startTimers();
                  if (this.pendingStartResolve) {
                    const r = this.pendingStartResolve;
                    this.pendingStartResolve = null;
                    this.pendingStartReject = null;
                    r(dur);
                  } else {
                    this.callbacks.onPlaying(dur);
                  }
                } else if (state === 2) {
                  this.playing = false;
                  this.stopTimers();
                  this.callbacks.onPaused();
                } else if (state === 0) {
                  this.playing = false;
                  this.stopTimers();
                  this.callbacks.onEnded();
                }
              },
              onError: (ev) => {
                if (!this.active) return;
                const msg = mapYtError(ev.data);
                this.playing = false;
                this.stopTimers();
                if (this.pendingStartReject) {
                  const rej = this.pendingStartReject;
                  this.pendingStartResolve = null;
                  this.pendingStartReject = null;
                  rej(new Error(msg));
                } else {
                  this.callbacks.onError(msg);
                }
              },
            },
          });
        }),
    );

    return this.readyPromise;
  }

  async loadAndPlay(
    videoId: string,
    volume: number,
    resumePosSecs = 0,
  ): Promise<number> {
    this.active = true;
    this.playing = false;
    this.stopTimers();

    if (this.pendingStartReject) {
      this.pendingStartReject(new Error("Superseded by newer track"));
      this.pendingStartResolve = null;
      this.pendingStartReject = null;
    }

    const player = await this.ensurePlayer();
    player.setVolume(Math.round(Math.max(0, Math.min(1, volume)) * 100));

    return new Promise<number>((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pendingStartReject) {
          this.pendingStartResolve = null;
          this.pendingStartReject = null;
          reject(new Error("Timed out starting YouTube embed playback"));
        }
      }, 15_000);

      this.pendingStartResolve = (dur) => {
        clearTimeout(timer);
        resolve(dur);
      };
      this.pendingStartReject = (err) => {
        clearTimeout(timer);
        reject(err);
      };

      player.loadVideoById({
        videoId,
        startSeconds: resumePosSecs > 0 ? Math.floor(resumePosSecs) : 0,
      });
      player.playVideo();
    });
  }

  play(): void {
    if (!this.active || !this.player) return;
    this.player.playVideo();
  }

  pause(): void {
    if (!this.active || !this.player) return;
    this.player.pauseVideo();
  }

  stop(): void {
    this.active = false;
    this.playing = false;
    this.stopTimers();
    if (this.pendingStartReject) {
      this.pendingStartReject(new Error("Stopped"));
      this.pendingStartResolve = null;
      this.pendingStartReject = null;
    }
    try {
      this.player?.stopVideo();
    } catch {
      // ignore unready stop
    }
  }

  destroy(): void {
    this.stop();
    try {
      this.player?.destroy();
    } catch {
      // ignore unready destroy
    }
    this.player = null;
    this.readyPromise = null;
    if (this.containerEl) {
      this.containerEl.remove();
      this.containerEl = null;
    }
  }

  seek(positionSecs: number): void {
    if (!this.active || !this.player) return;
    this.player.seekTo(Math.max(0, positionSecs), true);
    const dur = this.player.getDuration() || 0;
    this.callbacks.onPositionTick(positionSecs, dur);
  }

  setVolume(volume: number): void {
    try {
      this.player?.setVolume(Math.round(Math.max(0, Math.min(1, volume)) * 100));
    } catch {
      // ignore unready volume
    }
  }

  private startTimers(): void {
    this.stopTimers();
    this.positionTimer = setInterval(() => {
      if (!this.active || !this.playing || !this.player) return;
      const pos = this.player.getCurrentTime() || 0;
      const dur = this.player.getDuration() || 0;
      this.callbacks.onPositionTick(pos, dur);
    }, 250);

    // Cross-origin iframe cannot expose PCM samples; emit a gentle cadence pulse while active.
    this.levelTimer = setInterval(() => {
      if (!this.active || !this.playing) return;
      if (typeof document !== "undefined" && document.hidden) return;
      this.phase += 0.35;
      const level = 0.24 + 0.14 * Math.abs(Math.sin(this.phase));
      const bass = 0.28 + 0.18 * Math.abs(Math.sin(this.phase * 0.7));
      this.callbacks.onAudioLevel({
        level,
        bass,
        peak: Math.min(1, Math.max(level, bass) + 0.08),
      });
    }, 80);
  }

  private stopTimers(): void {
    if (this.positionTimer !== null) {
      clearInterval(this.positionTimer);
      this.positionTimer = null;
    }
    if (this.levelTimer !== null) {
      clearInterval(this.levelTimer);
      this.levelTimer = null;
    }
    this.callbacks.onAudioLevel({ level: 0, bass: 0, peak: 0 });
  }
}
