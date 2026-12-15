import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { mount } from "svelte";
import "@tunify/ui/app.css";
import App from "@tunify/ui/App.svelte";
import { configureTunifyTransport } from "@tunify/ui/bridge";
import type { UpdateInfo } from "@tunify/shared-types";

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const GITHUB_RELEASES_TAG_BASE = "https://github.com/GokulAnand14/Tunify/releases/tag";

let pendingUpdate: Update | null = null;

function normalizeVer(raw: string): string {
  return raw.trim().replace(/^[vV]/, "");
}

async function releasePendingUpdate(): Promise<void> {
  if (!pendingUpdate) return;
  const prev = pendingUpdate;
  pendingUpdate = null;
  await prev.close().catch(() => {});
}

function mapUpdateToInfo(update: Update): UpdateInfo {
  const latest = normalizeVer(update.version);
  const current = normalizeVer(update.currentVersion);
  const releaseUrl = `${GITHUB_RELEASES_TAG_BASE}/v${latest}`;
  return {
    current_version: current,
    latest_version: latest,
    update_available: true,
    release_name: `Tunify v${latest}`,
    release_notes: update.body?.trim() ?? "",
    release_url: releaseUrl,
    download_url: releaseUrl,
    published_at: update.date,
    platform: "desktop",
    can_auto_install: true,
  };
}

function configureDesktopTransport() {
  configureTunifyTransport({
    kind: "tauri",
    invoke: <T>(command: string, args?: Record<string, unknown>) => invoke<T>(command, args),
    listen: <T>(event: string, cb: (payload: T) => void) =>
      listen<T>(event, (ev) => cb(ev.payload)),
    async openExternalUrl(url: string) {
      try {
        await openUrl(url);
      } catch {
        window.open(url, "_blank", "noopener,noreferrer");
      }
    },
    async checkForDesktopUpdate() {
      await releasePendingUpdate();
      const update = await check({ timeout: 10000 });
      if (!update) return null;
      pendingUpdate = update;
      return mapUpdateToInfo(update);
    },
    async installDesktopUpdate(onProgress) {
      const update = pendingUpdate ?? (await check({ timeout: 10000 }));
      if (!update) {
        throw new Error("No installable update was found for this platform.");
      }
      pendingUpdate = update;

      let downloadedBytes = 0;
      let totalBytes: number | undefined;
      try {
        await update.downloadAndInstall(
          (event) => {
            if (event.event === "Started") {
              totalBytes = event.data.contentLength;
              onProgress?.({ phase: "downloading", downloadedBytes: 0, totalBytes });
            } else if (event.event === "Progress") {
              downloadedBytes += event.data.chunkLength;
              onProgress?.({ phase: "downloading", downloadedBytes, totalBytes });
            } else if (event.event === "Finished") {
              onProgress?.({ phase: "installing", downloadedBytes, totalBytes });
            }
          },
          { restartAfterInstall: true },
        );
        pendingUpdate = null;

        // On Windows, Tauri's NSIS/MSI updater exits and relaunches the installer itself.
        if (!/Windows/i.test(navigator.userAgent)) {
          onProgress?.({ phase: "restarting", downloadedBytes, totalBytes });
          await relaunch();
        }
      } catch (err) {
        await releasePendingUpdate();
        throw err;
      }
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
