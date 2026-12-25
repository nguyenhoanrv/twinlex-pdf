/// <reference types="vitest/config" />

import { createRequire } from "node:module";
import path from "node:path";
import process from "node:process";
import { fileURLToPath, URL } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, normalizePath } from "vite";
import { viteStaticCopy } from "vite-plugin-static-copy";

const host = process.env.TAURI_DEV_HOST;
const pdfjsDir = path.dirname(createRequire(import.meta.url).resolve("pdfjs-dist/package.json"));
// Tests compare displayed times ("đọc lúc 09:00 hôm nay") in Vietnam time; CI machines run in UTC. Set before vitest creates its workers.
if (process.env.VITEST) process.env.TZ = "Asia/Ho_Chi_Minh";

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [
    react(),
    tailwindcss(),
    // pdf.js CMaps, standard fonts, wasm and color profiles (see src/pdf/pdfjs-assets.ts): Japanese PDFs have unreadable text without CMaps
    viteStaticCopy({
      // npm workspaces hoist pdfjs-dist to node_modules at the repo root, so the package directory is resolved rather than hard-coded.
      // These directories are flat (no subdirectories), so they are copied flat into pdfjs/<dir>.
      targets: ["cmaps", "standard_fonts", "wasm", "iccs"].map((dir) => ({
        src: normalizePath(path.join(pdfjsDir, dir, "*")),
        dest: `pdfjs/${dir}`,
        rename: { stripBase: true },
      })),
    }),
  ],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },

  // The dialog tests render a large tree several times in one test: on the slower Windows runner they took more than the 5 s default.
  test: { include: ["src/**/*.test.{ts,tsx}"], testTimeout: 30_000 },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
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
