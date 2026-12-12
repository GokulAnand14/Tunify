import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import { mount } from "svelte";
import "@tunify/ui/app.css";
import App from "@tunify/ui/App.svelte";
import { configureTunifyTransport } from "@tunify/ui/bridge";

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

configureTunifyTransport({
  kind: isTauri ? "tauri" : "web",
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
  windowAction(action) {
    if (!isTauri) return;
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

const app = mount(App, {
  target: document.getElementById("app")!,
});

export default app;
