import { resolve } from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const linuxLegacy = process.env.AZIP_LINUX_LEGACY === "1";
const linuxAlias = (file: string) => resolve("src", "compat", "linux", file);

export default defineConfig({
  plugins: [react()],
  resolve: linuxLegacy ? {
    alias: {
      "@tauri-apps/api/core": linuxAlias("core.ts"),
      "@tauri-apps/api/event": linuxAlias("event.ts"),
      "@tauri-apps/api/window": linuxAlias("window.ts"),
      "@tauri-apps/api/app": linuxAlias("app.ts"),
      "@tauri-apps/plugin-dialog": linuxAlias("dialog.ts"),
    },
  } : undefined,
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: process.env.TAURI_DEV_HOST || "0.0.0.0",
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    target: "es2022",
    minify: "esbuild",
    sourcemap: false,
  },
});
