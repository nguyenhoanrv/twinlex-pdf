import { defineConfig } from "@playwright/test";

const PORT = 1431;
const url = `http://localhost:${PORT}/perf/index.html`;

/** WebKit, as in the app on macOS and Linux; one test at a time, because each one measures time. */
export default defineConfig({
  testDir: ".",
  outputDir: "results",
  workers: 1,
  timeout: 60_000,
  globalTimeout: 300_000,
  // a shared CI machine can stall: only a slowness that shows up again is a failure
  retries: 2,
  use: { baseURL: url, browserName: "webkit", viewport: { width: 1440, height: 900 } },
  webServer: {
    command: `npx vite preview --config perf/vite.config.ts --port ${PORT} --strictPort`,
    cwd: "..",
    url,
    timeout: 20_000,
    reuseExistingServer: false,
  },
});
