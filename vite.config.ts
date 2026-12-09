// ./vite.config.ts
/** Vite/Tauri development and production bundler configuration. */
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// @ts-expect-error process is a nodejs global injected by Tauri's dev env
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [react()],

  build: {
    rolldownOptions: {
      output: {
        // Third-party code (React, the icon set, the Tauri bridge) is its own file: it changes rarely, so it is cached apart from the app's own code.
        codeSplitting: { groups: [{ name: "vendor", test: /node_modules/ }] },
      },
    },
  },

  // Move the Vite transform cache out of node_modules so it survives
  // `npm install` and can be targeted independently by `npm run clean`.
  cacheDir: ".vite",

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // Scan only the app's own entry for dependencies (not reference checkouts under scratch/).
  optimizeDeps: { entries: ["index.html"] },
  // 2. tauri expects a fixed port, fail if that port is not available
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
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
