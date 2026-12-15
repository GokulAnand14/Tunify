import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig, type Plugin } from "vite";
import { handleYtProxyNode } from "../web/server/ytProxyHandler";

const host = process.env.TAURI_DEV_HOST;

function webProxyMiddlewarePlugin(): Plugin {
  const attach = (middlewares: {
    use: (path: string, handler: (req: never, res: never, next: () => void) => void) => void;
  }) => {
    middlewares.use("/api/yt-proxy", (req, res, next) => {
      void handleYtProxyNode(req, res).catch(() => next());
    });
  };

  return {
    name: "tunify-dev-yt-proxy",
    configureServer(server) {
      attach(server.middlewares as never);
    },
    configurePreviewServer(server) {
      attach(server.middlewares as never);
    },
  };
}

export default defineConfig({
  plugins: [svelte(), webProxyMiddlewarePlugin()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
});
