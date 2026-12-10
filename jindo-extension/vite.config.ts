import { resolve } from "node:path";
import { defineConfig } from "vite";

/**
 * Default Vite config targeting the extension popup entry for standalone preview.
 * Full Manifest V3 bundling (popup + service worker + IIFE content script) is
 * orchestrated via `scripts/build.ts` (`bun run build`).
 */
export default defineConfig({
  root: resolve(__dirname, "src/popup"),
  base: "./",
  publicDir: resolve(__dirname, "public"),
  build: {
    outDir: resolve(__dirname, "dist"),
    emptyOutDir: true,
    sourcemap: false,
    rollupOptions: {
      input: resolve(__dirname, "src/popup/popup.html"),
    },
  },
});
