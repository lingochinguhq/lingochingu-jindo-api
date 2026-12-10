import { existsSync, rmSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build, type InlineConfig } from "vite";
import { generateExtensionIcons } from "./generate-icons";

const currentDir = dirname(fileURLToPath(import.meta.url));
const rootDir = resolve(currentDir, "..");
const distDir = resolve(rootDir, "dist");
const publicIconsDir = resolve(rootDir, "public/icons");
const watchMode = process.argv.includes("--watch");

async function buildExtension(): Promise<void> {
  // Ensure crisp PNG icons exist in public/icons before Vite copies public/
  if (!existsSync(resolve(publicIconsDir, "icon-128.png"))) {
    generateExtensionIcons(publicIconsDir);
  }

  if (!watchMode && existsSync(distDir)) {
    rmSync(distDir, { recursive: true, force: true });
  }

  const sharedWatch = watchMode ? {} : null;

  // 1. Popup HTML + CSS + TS bundle (also copies public/manifest.json & public/icons/*)
  const popupConfig: InlineConfig = {
    configFile: false,
    root: resolve(rootDir, "src/popup"),
    base: "./",
    publicDir: resolve(rootDir, "public"),
    logLevel: "info",
    build: {
      outDir: distDir,
      emptyOutDir: !watchMode,
      sourcemap: watchMode,
      watch: sharedWatch,
      rollupOptions: {
        input: resolve(rootDir, "src/popup/popup.html"),
        output: {
          entryFileNames: "assets/popup.js",
          chunkFileNames: "assets/[name].js",
          assetFileNames: "assets/[name][extname]",
        },
      },
    },
  };

  // 2. Manifest V3 Background Service Worker (single self-contained ES module)
  const backgroundConfig: InlineConfig = {
    configFile: false,
    root: rootDir,
    publicDir: false,
    logLevel: "info",
    build: {
      outDir: distDir,
      emptyOutDir: false,
      sourcemap: watchMode,
      watch: sharedWatch,
      lib: {
        entry: resolve(rootDir, "src/background/service_worker.ts"),
        name: "JindoBackground",
        formats: ["es"],
        fileName: () => "background.js",
      },
      rollupOptions: {
        output: {
          inlineDynamicImports: true,
        },
      },
    },
  };

  // 3. Content Script Injector (single self-contained IIFE — zero external imports on IG/X)
  const contentConfig: InlineConfig = {
    configFile: false,
    root: rootDir,
    publicDir: false,
    logLevel: "info",
    build: {
      outDir: distDir,
      emptyOutDir: false,
      sourcemap: watchMode,
      watch: sharedWatch,
      lib: {
        entry: resolve(rootDir, "src/content/injector.ts"),
        name: "JindoContent",
        formats: ["iife"],
        fileName: () => "content.js",
      },
      rollupOptions: {
        output: {
          inlineDynamicImports: true,
        },
      },
    },
  };

  await build(popupConfig);
  await build(backgroundConfig);
  await build(contentConfig);

  console.log(`\n✓ Jindo MV3 extension bundled cleanly to ${distDir}`);
}

buildExtension().catch((err) => {
  console.error("Failed to build Jindo extension:", err);
  process.exit(1);
});
