import { App as CapacitorApp } from "@capacitor/app";
import { Capacitor, registerPlugin, type PluginListenerHandle } from "@capacitor/core";
import { Haptics, ImpactStyle } from "@capacitor/haptics";
import { StatusBar, Style } from "@capacitor/status-bar";
import type { UpdateDownloadProgress, UpdateInfo } from "@tunify/shared-types";
import type { DeckTheme, HapticStyle, TunifyTransport } from "@tunify/ui/bridge";

interface EngineConfig {
  rpcUrl: string;
  proxyUrl: string;
  token: string;
}

interface ApkUpdateResult {
  status: "installer_launched" | "permission_required";
}

interface TunifyEnginePlugin {
  startEngine(): Promise<EngineConfig>;
  setSystemBars(options: { backgroundColor: string }): Promise<void>;
  installApkUpdate(options: {
    url: string;
    fileName?: string;
    sha256?: string;
  }): Promise<ApkUpdateResult>;
  addListener(
    eventName: "apkUpdateProgress",
    listenerFunc: (data: UpdateDownloadProgress) => void,
  ): Promise<PluginListenerHandle>;
}

const TunifyEngine = registerPlugin<TunifyEnginePlugin>("TunifyEngine");

const THEME_BAR_COLORS: Record<DeckTheme, string> = {
  paper: "#121316",
  crimson: "#121316",
  noir: "#0e0f12",
};

export function createCapacitorTransport(): TunifyTransport {
  const isNative = Capacitor.isNativePlatform();
  let enginePromise: Promise<EngineConfig> | null = null;
  let activeUpdateListener: PluginListenerHandle | null = null;
  let ws: WebSocket | null = null;
  let wsConnecting = false;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let reconnectDelayMs = 350;
  const listeners = new Map<string, Set<(payload: unknown) => void>>();

  function ensureEngine(): Promise<EngineConfig> {
    if (!isNative) {
      return Promise.reject(
        new Error("Tunify native engine is only available inside the Android Capacitor shell"),
      );
    }
    if (!enginePromise) {
      enginePromise = TunifyEngine.startEngine().catch((err) => {
        enginePromise = null;
        throw err;
      });
    }
    return enginePromise;
  }

  function hasListeners(): boolean {
    for (const set of listeners.values()) {
      if (set.size > 0) return true;
    }
    return false;
  }

  async function ensureWebSocket(): Promise<void> {
    if (!isNative || !hasListeners() || ws || wsConnecting) return;
    wsConnecting = true;
    try {
      const cfg = await ensureEngine();
      const wsBase = cfg.rpcUrl.replace(/^http:/, "ws:").replace(/^https:/, "wss:");
      const socket = new WebSocket(`${wsBase}/api/ws?token=${encodeURIComponent(cfg.token)}`);
      socket.onopen = () => {
        reconnectDelayMs = 350;
      };
      socket.onmessage = (msg) => {
        try {
          const env = JSON.parse(String(msg.data)) as { event?: string; payload?: unknown };
          if (!env.event) return;
          const set = listeners.get(env.event);
          if (!set) return;
          for (const cb of set) {
            cb(env.payload);
          }
        } catch {
          // ignore malformed event envelope
        }
      };
      socket.onerror = () => {
        socket.close();
      };
      socket.onclose = () => {
        if (ws === socket) ws = null;
        if (hasListeners() && reconnectTimer === null) {
          reconnectTimer = setTimeout(() => {
            reconnectTimer = null;
            reconnectDelayMs = Math.min(3000, Math.round(reconnectDelayMs * 1.6));
            void ensureWebSocket();
          }, reconnectDelayMs);
        }
      };
      ws = socket;
    } catch {
      if (hasListeners() && reconnectTimer === null) {
        reconnectTimer = setTimeout(() => {
          reconnectTimer = null;
          reconnectDelayMs = Math.min(3000, Math.round(reconnectDelayMs * 1.6));
          void ensureWebSocket();
        }, reconnectDelayMs);
      }
    } finally {
      wsConnecting = false;
    }
  }

  if (typeof document !== "undefined") {
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible" && hasListeners() && !ws) {
        void ensureWebSocket();
      }
    });
  }

  return {
    kind: "capacitor",

    async invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
      const cfg = await ensureEngine();
      const resp = await fetch(`${cfg.rpcUrl}/api/rpc/${encodeURIComponent(command)}`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-Tunify-Token": cfg.token,
        },
        body: JSON.stringify(args ?? {}),
      });
      if (!resp.ok) {
        const errText = await resp.text().catch(() => `HTTP ${resp.status}`);
        throw new Error(errText || `Command ${command} failed with HTTP ${resp.status}`);
      }
      const text = await resp.text();
      if (!text) return undefined as T;
      return JSON.parse(text) as T;
    },

    async listen<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
      let set = listeners.get(event);
      if (!set) {
        set = new Set();
        listeners.set(event, set);
      }
      const wrapped = cb as (payload: unknown) => void;
      set.add(wrapped);
      void ensureWebSocket();

      return () => {
        set?.delete(wrapped);
        if (!hasListeners()) {
          if (reconnectTimer !== null) {
            clearTimeout(reconnectTimer);
            reconnectTimer = null;
          }
          ws?.close();
          ws = null;
        }
      };
    },

    async openExternalUrl(url: string): Promise<void> {
      let parsed: URL;
      try {
        parsed = new URL(url);
      } catch {
        throw new Error("Invalid external URL.");
      }
      if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
        throw new Error(`Blocked unsupported external URL protocol: ${parsed.protocol}`);
      }
      window.open(parsed.toString(), "_blank", "noopener,noreferrer");
    },

    async installAppUpdate(
      info: UpdateInfo,
      onProgress?: (progress: UpdateDownloadProgress) => void,
    ): Promise<void> {
      if (!isNative) {
        throw new Error("In-app APK updates require the native Android app.");
      }
      if (!info.download_url || !info.download_url.startsWith("https://")) {
        throw new Error("Release does not have a valid HTTPS APK download URL.");
      }

      if (activeUpdateListener) {
        await activeUpdateListener.remove().catch(() => {});
        activeUpdateListener = null;
      }

      let lastDownloaded = 0;
      let lastTotal: number | undefined;
      let awaitingPermissionReturn = false;

      const listener = await TunifyEngine.addListener("apkUpdateProgress", (ev) => {
        lastDownloaded = ev.downloadedBytes ?? lastDownloaded;
        lastTotal = ev.totalBytes ?? lastTotal;
        onProgress?.(ev);
        if (ev.phase === "prompted" && activeUpdateListener === listener) {
          void listener.remove().catch(() => {});
          activeUpdateListener = null;
        }
      });
      activeUpdateListener = listener;

      try {
        const res = await TunifyEngine.installApkUpdate({
          url: info.download_url,
          fileName: info.asset_name ?? undefined,
          sha256: info.sha256 ?? undefined,
        });
        if (res.status === "permission_required") {
          awaitingPermissionReturn = true;
          onProgress?.({
            phase: "permission_required",
            downloadedBytes: lastDownloaded,
            totalBytes: lastTotal,
          });
          return;
        }
        onProgress?.({
          phase: "prompted",
          downloadedBytes: lastDownloaded,
          totalBytes: lastTotal,
        });
      } finally {
        if (!awaitingPermissionReturn && activeUpdateListener === listener) {
          await listener.remove().catch(() => {});
          activeUpdateListener = null;
        }
      }
    },

    async onThemeChange(theme: DeckTheme): Promise<void> {
      if (!isNative) return;
      const color = THEME_BAR_COLORS[theme] ?? "#121316";
      try {
        await StatusBar.setStyle({ style: Style.Dark });
      } catch {
        // ignore status bar unavailable
      }
      try {
        await TunifyEngine.setSystemBars({ backgroundColor: color });
      } catch {
        // ignore system bar unavailable
      }
    },

    triggerHaptic(style: HapticStyle): void {
      if (!isNative) return;
      if (style === "selection") {
        void Haptics.selectionChanged().catch(() => {});
      } else if (style === "medium") {
        void Haptics.impact({ style: ImpactStyle.Medium }).catch(() => {});
      } else {
        void Haptics.impact({ style: ImpactStyle.Light }).catch(() => {});
      }
    },

    registerBackHandler(handler: () => boolean): () => void {
      if (!isNative) return () => {};
      let removed = false;
      const handlePromise = CapacitorApp.addListener("backButton", () => {
        if (!handler()) {
          void CapacitorApp.minimizeApp().catch(() => {});
        }
      });
      return () => {
        if (removed) return;
        removed = true;
        void handlePromise.then((handle) => handle.remove()).catch(() => {});
      };
    },
  };
}
