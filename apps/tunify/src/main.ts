import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import { relaunch } from "@tauri-apps/plugin-process";
import { mount } from "svelte";
import "@tunify/ui/app.css";
import App from "@tunify/ui/App.svelte";
import { configureTunifyTransport } from "@tunify/ui/bridge";
import type { UpdateInfo } from "@tunify/shared-types";

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const GITHUB_RELEASES_TAG_BASE = "https://github.com/GokulAnand14/Tunify/releases/tag";

interface DesktopUpdateMetadata {
  currentVersion: string;
  version: string;
  body?: string | null;
  date?: string | null;
}

type DesktopDownloadEvent =
  | { event: "Started"; data: { contentLength?: number | null } }
  | { event: "Progress"; data: { chunkLength: number } }
  | { event: "Finished" };

function normalizeVer(raw: string): string {
  return raw.trim().replace(/^[vV]/, "");
}

function mapUpdateToInfo(meta: DesktopUpdateMetadata, manifestUrl?: string): UpdateInfo {
  const latest = normalizeVer(meta.version);
  const current = normalizeVer(meta.currentVersion);
  const releaseUrl = `${GITHUB_RELEASES_TAG_BASE}/v${latest}`;
  const isPrerelease = latest.includes("-");
  return {
    current_version: current,
    latest_version: latest,
    update_available: true,
    release_name: `Tunify v${latest}`,
    release_notes: meta.body?.trim() ?? "",
    release_url: releaseUrl,
    download_url: releaseUrl,
    manifest_url: manifestUrl,
    published_at: meta.date ?? undefined,
    platform: "desktop",
    is_prerelease: isPrerelease,
    channel: isPrerelease ? "beta" : "stable",
    can_auto_install: true,
  };
}

function parseSafeExternalUrl(raw: string): string | null {
  try {
    const parsed = new URL(raw.trim());
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return null;
    }
    return parsed.toString();
  } catch {
    return null;
  }
}

function configureDesktopTransport() {
  configureTunifyTransport({
    kind: "tauri",
    invoke: <T>(command: string, args?: Record<string, unknown>) => invoke<T>(command, args),
    listen: <T>(event: string, cb: (payload: T) => void) =>
      listen<T>(event, (ev) => cb(ev.payload)),
    async openExternalUrl(url: string) {
      const safeUrl = parseSafeExternalUrl(url);
      if (!safeUrl) {
        throw new Error("Blocked external URL with unsupported scheme.");
      }
      try {
        await openUrl(safeUrl);
      } catch {
        window.open(safeUrl, "_blank", "noopener,noreferrer");
      }
    },
    async checkForDesktopUpdate(manifestUrl?: string) {
      const meta = await invoke<DesktopUpdateMetadata | null>("desktop_check_update", {
        manifestUrl: manifestUrl ?? null,
      });
      if (!meta) return null;
      return mapUpdateToInfo(meta, manifestUrl);
    },
    async installDesktopUpdate(onProgress, info) {
      let downloadedBytes = 0;
      let totalBytes: number | undefined;
      const channel = new Channel<DesktopDownloadEvent>((event) => {
        if (event.event === "Started") {
          totalBytes = event.data.contentLength ?? undefined;
          onProgress?.({ phase: "downloading", downloadedBytes: 0, totalBytes });
        } else if (event.event === "Progress") {
          downloadedBytes += event.data.chunkLength;
          onProgress?.({ phase: "downloading", downloadedBytes, totalBytes });
        } else if (event.event === "Finished") {
          onProgress?.({ phase: "installing", downloadedBytes, totalBytes });
        }
      });

      await invoke<void>("desktop_install_update", {
        onEvent: channel,
        manifestUrl: info?.manifest_url ?? null,
      });

      onProgress?.({ phase: "restarting", downloadedBytes, totalBytes });
      if (/Windows/i.test(navigator.userAgent)) {
        // On Windows, tauri-plugin-updater launches the NSIS/MSI installer and calls
        // std::process::exit(0). If control returns and the process is still alive
        // after a short grace period, surface a clear error instead of hanging silently.
        await new Promise((resolve) => window.setTimeout(resolve, 3000));
        throw new Error(
          "Update installer finished launching, but Tunify did not restart automatically. Please close Tunify to complete the update.",
        );
      }
      await relaunch();
    },
    windowAction(action) {
      try {
        const win = getCurrentWindow();
        if (action === "minimize") return win.minimize();
        if (action === "toggleMaximize") return win.toggleMaximize();
        return win.close();
      } catch {
        // ignore outside Tauri runtime
      }
    },
  });
}

async function bootstrap() {
  if (isTauri) {
    configureDesktopTransport();
  } else {
    const { createWebTransport } = await import("@tunify/ui/webTransport");
    configureTunifyTransport(createWebTransport());
  }

  mount(App, {
    target: document.getElementById("app")!,
  });
}

void bootstrap();
