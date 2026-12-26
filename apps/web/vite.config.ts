import { createHash } from "node:crypto";
import type { IncomingMessage, ServerResponse } from "node:http";
import { resolve } from "node:path";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig, type Plugin } from "vite";
import { handleYtProxyNode } from "./server/ytProxyHandler";

function tunifyWebServerPlugin(): Plugin {
  const attach = (middlewares: {
    use: (
      pathOrHandler:
        | string
        | ((req: IncomingMessage, res: ServerResponse, next: () => void) => void),
      handler?: (req: IncomingMessage, res: ServerResponse, next: () => void) => void,
    ) => void;
  }) => {
    middlewares.use((req, _res, next) => {
      const pathname = req.url?.split("?")[0];
      if (pathname === "/play" || pathname === "/play/") {
        const query = req.url?.includes("?") ? req.url.slice(req.url.indexOf("?")) : "";
        req.url = `/play.html${query}`;
      }
      next();
    });
    middlewares.use("/api/yt-proxy", (req, res) => {
      void handleYtProxyNode(req, res).catch(() => {
        if (!res.headersSent) {
          res.statusCode = 500;
          res.setHeader("Content-Type", "application/json; charset=utf-8");
          res.setHeader("X-Content-Type-Options", "nosniff");
          res.end(JSON.stringify({ error: "proxy_internal_error" }));
        } else if (!res.writableEnded) {
          res.end();
        }
      });
    });
  };

  return {
    name: "tunify-web-server",
    configureServer(server) {
      attach(server.middlewares as never);
    },
    configurePreviewServer(server) {
      attach(server.middlewares as never);
    },
  };
}

function tunifyPwaServiceWorkerPlugin(): Plugin {
  return {
    name: "tunify-pwa-sw",
    apply: "build",
    generateBundle(_options, bundle) {
      const assetUrls = Object.keys(bundle)
        .filter((name) => name.startsWith("assets/") && /\.(js|css)$/i.test(name))
        .sort()
        .map((name) => `/${name}`);

      const precacheUrls = ["/play.html", "/favicon.svg", "/manifest.webmanifest", ...assetUrls];
      const hash = createHash("sha256")
        .update(precacheUrls.join("\n"))
        .digest("hex")
        .slice(0, 12);

      const swSource = `const CACHE_PREFIX = "tunify-web-";
const CACHE_NAME = CACHE_PREFIX + ${JSON.stringify(hash)};
const PRECACHE_URLS = ${JSON.stringify(precacheUrls, null, 2)};

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME).then((cache) => cache.addAll(PRECACHE_URLS))
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((key) => key.startsWith(CACHE_PREFIX) && key !== CACHE_NAME)
            .map((key) => caches.delete(key))
        )
      )
      .then(() => self.clients.claim())
  );
});

self.addEventListener("message", (event) => {
  if (event.data && event.data.type === "SKIP_WAITING") {
    self.skipWaiting();
  }
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;

  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.startsWith("/api/")) return;

  if (req.mode === "navigate" && (url.pathname === "/play" || url.pathname === "/play/" || url.pathname === "/play.html")) {
    event.respondWith(
      fetch(req)
        .then((resp) => {
          if (resp.ok && resp.type === "basic") {
            const copy = resp.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put("/play.html", copy));
          }
          return resp;
        })
        .catch(() => caches.match("/play.html").then((cached) => cached || Response.error()))
    );
    return;
  }

  if (url.pathname.startsWith("/assets/") || url.pathname === "/favicon.svg" || url.pathname === "/manifest.webmanifest") {
    event.respondWith(
      caches.match(req).then((cached) => {
        if (cached) return cached;
        return fetch(req).then((resp) => {
          if (resp.ok && resp.type === "basic") {
            const copy = resp.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put(req, copy));
          }
          return resp;
        });
      })
    );
  }
});
`;

      this.emitFile({
        type: "asset",
        fileName: "sw.js",
        source: swSource,
      });
    },
  };
}

export default defineConfig({
  plugins: [svelte(), tunifyWebServerPlugin(), tunifyPwaServiceWorkerPlugin()],
  clearScreen: false,
  build: {
    rollupOptions: {
      input: {
        main: resolve(__dirname, "index.html"),
        play: resolve(__dirname, "play.html"),
      },
      output: {
        manualChunks(id) {
          if (id.includes("youtubei.js")) return "vendor-yt";
          if (id.includes("googlevideo") || id.includes("bgutils-js")) return "vendor-sabr";
          if (id.includes("lucide-svelte")) return "vendor-icons";
        },
      },
    },
  },
  server: {
    port: 5176,
    strictPort: true,
    host: true,
  },
});
