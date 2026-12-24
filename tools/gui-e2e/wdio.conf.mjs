import { execFileSync, spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { LAUNCHER, makeEnv, writeLauncher } from "./helpers/env.mjs";

// TWINLEX_APPIMAGE_FILE: the packaged .AppImage under test (the release file, not the binary of the build tree, so AppRun is exercised).
const APPIMAGE = resolve(process.env.TWINLEX_APPIMAGE_FILE ?? "");
const OUT = resolve(process.env.E2E_OUT ?? "out");
let driver;
const stubs = [];

export const config = {
  runner: "local",
  logLevel: process.env.E2E_LOG ?? "warn",
  specs: ["./specs/*.spec.mjs"],
  maxInstances: 1, // one display, one app at a time
  hostname: "127.0.0.1",
  port: 4444,
  path: "/",
  capabilities: [{ maxInstances: 1, "tauri:options": { application: LAUNCHER } }],
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: { timeout: 120_000 },
  waitforTimeout: 30_000,

  onPrepare() {
    mkdirSync(OUT, { recursive: true });
    driver = spawn("tauri-driver", [], { stdio: [null, process.stdout, process.stderr] });
    // The fake OpenAI-compatible server (packages/core/tests/support/stub_llm.py), started by the command in TWINLEX_E2E_STUB (without
    // --port): one answering at once on 9911, one answering after 4 s on 9912 (so a test has time to cancel a translation midway).
    if (process.env.TWINLEX_E2E_STUB) {
      for (const args of ["--port 9911", "--port 9912 --delay 4"])
        stubs.push(spawn(`exec ${process.env.TWINLEX_E2E_STUB} ${args}`, { shell: true, stdio: "inherit" }));
    }
  },
  onComplete() {
    driver?.kill();
    for (const s of stubs) s.kill();
  },
  beforeSession(_c, _caps, specs) {
    const name = specs[0].split("/").pop().replace(".spec.mjs", "");
    const env = makeEnv(name);
    process.env.E2E_HOME = env.home;
    writeLauncher(env.dirs, APPIMAGE);
  },
  afterTest(test) {
    // A picture at the end of every test, to look at by eye, not only on failure. It is taken from the X display itself: the
    // WebDriver screenshot of WebKitGTK can hang for minutes once the page has been idle under Xvfb.
    const file = join(OUT, `${test.parent}-${test.title}`.replace(/[^\w.-]+/g, "_") + ".png");
    try {
      execFileSync("import", ["-window", "root", file], { timeout: 15_000 });
    } catch {}
  },
};
