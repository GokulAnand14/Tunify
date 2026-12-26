import { mount } from "svelte";
import "@tunify/ui/app.css";
import App from "@tunify/ui/App.svelte";
import { configureTunifyTransport } from "@tunify/ui/bridge";
import { createWebTransport, notifyWebUpdateAvailable } from "@tunify/ui/webTransport";

window.addEventListener("error", (event) => {
  console.error("[tunify-web] uncaught error:", event.error ?? event.message);
});

window.addEventListener("unhandledrejection", (event) => {
  console.error("[tunify-web] unhandled rejection:", event.reason);
});

function registerServiceWorker(): void {
  if (!import.meta.env.PROD || !("serviceWorker" in navigator)) return;

  let reloading = false;
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (reloading) return;
    reloading = true;
    window.location.reload();
  });

  const emitUpdateAvailable = (waiting: ServiceWorker) => {
    const applySwUpdate = async () => {
      waiting.postMessage({ type: "SKIP_WAITING" });
    };
    notifyWebUpdateAvailable(null, applySwUpdate);
    window.dispatchEvent(
      new CustomEvent("tunify:sw-update", {
        detail: { apply: applySwUpdate },
      }),
    );
  };

  window.addEventListener("load", () => {
    void navigator.serviceWorker
      .register("/sw.js")
      .then((registration) => {
        if (registration.waiting) {
          emitUpdateAvailable(registration.waiting);
        }

        registration.addEventListener("updatefound", () => {
          const installing = registration.installing;
          if (!installing) return;
          installing.addEventListener("statechange", () => {
            if (installing.state === "installed" && navigator.serviceWorker.controller) {
              emitUpdateAvailable(installing);
            }
          });
        });
      })
      .catch((err) => {
        console.warn("[tunify-web] service worker registration failed:", err);
      });
  });
}

configureTunifyTransport(createWebTransport());

const target = document.getElementById("app");
if (!target) {
  throw new Error("Missing #app mount node");
}

const app = mount(App, { target });
registerServiceWorker();

export default app;
