import { resolve } from "node:path";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig, type Plugin } from "vite";
import { handleYtProxyNode } from "./server/ytProxyHandler";

function tunifyWebServerPlugin(): Plugin {
  const attach = (middlewares: {
    use: (
      pathOrHandler: string | ((req: { url?: string }, res: never, next: () => void) => void),
      handler?: (req: never, res: never, next: () => void) => void,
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
    middlewares.use("/api/yt-proxy", (req, res, next) => {
      void handleYtProxyNode(req, res).catch(() => next());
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

export default defineConfig({
  plugins: [svelte(), tunifyWebServerPlugin()],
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
