import { fileURLToPath } from "node:url";
import { defineConfig, mergeConfig } from "vite";
import app from "../vite.config.ts";

const at = (path: string) => fileURLToPath(new URL(path, import.meta.url));

/** The production build of the app, with perf/index.html as its page and the generated book as its public files. */
export default defineConfig(() =>
  mergeConfig(app({ command: "build", mode: "production" }), {
    root: at(".."), // Tailwind looks for class names from here
    publicDir: at("public"),
    build: { outDir: at("site"), emptyOutDir: true, rolldownOptions: { input: at("index.html") } },
  }),
);
