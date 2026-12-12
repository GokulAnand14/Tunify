import type { CapacitorConfig } from "@capacitor/cli";

const config: CapacitorConfig = {
  appId: "dev.tunify.app",
  appName: "Tunify",
  webDir: "dist",
  server: {
    androidScheme: "http",
  },
  android: {
    backgroundColor: "#121316",
  },
  plugins: {
    StatusBar: {
      overlaysWebView: false,
      style: "DARK",
      backgroundColor: "#121316",
    },
  },
};

export default config;
