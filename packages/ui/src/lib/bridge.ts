import type {
  AudioLevel,
  PlaybackState,
  Track,
  UpdateDownloadProgress,
  UpdateInfo,
} from "@tunify/shared-types";

export type DeckTheme = "paper" | "crimson" | "noir";
export type HapticStyle = "light" | "medium" | "selection";

export interface MobileAudioController {
  syncMetadata: (state: PlaybackState) => void;
  destroy: () => void;
}

export interface MobileAudioOptions {
  onPlaybackSync: (next: PlaybackState) => void;
  onAudioLevel: (lvl: AudioLevel) => void;
  onEndedNext: () => void;
  onPrevious: () => void;
  onSeek: (secs: number) => void;
  onTogglePlayPause: () => void;
  onError?: (trackId: string, message: string) => void;
}

export function isSafeExternalUrl(url: string): boolean {
  if (!url || typeof url !== "string") return false;
  let parsed: URL;
  try {
    parsed = new URL(url.trim());
  } catch {
    return false;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return false;
  }
  if (parsed.username || parsed.password) {
    return false;
  }
  return true;
}

export interface TunifyTransport {
  readonly kind: "tauri" | "capacitor" | "web";
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  listen<T>(event: string, cb: (payload: T) => void): Promise<() => void>;
  openExternalUrl(url: string): Promise<void>;
  windowAction?(action: "minimize" | "toggleMaximize" | "close"): Promise<void> | void;
  onThemeChange?(theme: DeckTheme): Promise<void> | void;
  triggerHaptic?(style: HapticStyle): void;
  registerBackHandler?(handler: () => boolean): () => void;
  setupMobileAudio?(options: MobileAudioOptions): MobileAudioController;
  isAudioCached?(videoId: string): Promise<boolean>;
  ingestAudioBytes?(videoId: string, ext: string, bytes: Uint8Array): Promise<void>;
  beginStreamSession?(
    videoId: string,
    mimeCodec: string,
    meta: { codec: string; bitrateKbps: number; sourceHost: string },
  ): boolean;
  pushStreamChunk?(videoId: string, chunk: Uint8Array): Promise<void> | void;
  finishStreamSession?(videoId: string, fullBytes: Uint8Array, ext: string): Promise<void>;
  abortStreamSession?(videoId: string): void;
  fallbackPlayTrack?(track: Track): Promise<PlaybackState | null>;
  checkForDesktopUpdate?(manifestUrl?: string): Promise<UpdateInfo | null>;
  installDesktopUpdate?(
    onProgress?: (progress: UpdateDownloadProgress) => void,
    info?: UpdateInfo | null,
  ): Promise<void>;
  installAppUpdate?(
    info: UpdateInfo,
    onProgress?: (progress: UpdateDownloadProgress) => void,
  ): Promise<void>;
  applyWebUpdate?(): Promise<void>;
}

const fallbackTransport: TunifyTransport = {
  kind: "web",
  async invoke<T>(command: string): Promise<T> {
    throw new Error(`Tunify transport not configured for command: ${command}`);
  },
  async listen(): Promise<() => void> {
    return () => {};
  },
  async openExternalUrl(url: string): Promise<void> {
    if (!isSafeExternalUrl(url)) {
      throw new Error(`Blocked unsafe external URL: ${url}`);
    }
    window.open(url, "_blank", "noopener,noreferrer");
  },
};

let activeTransport: TunifyTransport = fallbackTransport;

export function configureTunifyTransport(transport: TunifyTransport): void {
  activeTransport = transport;
}

export function getTunifyTransport(): TunifyTransport {
  return activeTransport;
}
