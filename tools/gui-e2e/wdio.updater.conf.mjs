// The updater checks: the t1 test build runs from a writable copy of its AppImage and asks a fake update server (updater/serve.py) for t2.
// Build both with updater/make-test-builds.sh first; see docs/development.md.

import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { makeEnv, writeLauncher } from "./helpers/env.mjs";
import { config as base } from "./wdio.conf.mjs";

const BUILDS = resolve(process.env.TWINLEX_UPDATER_BUILDS ?? "updater-builds");
const SERVE = join(fileURLToPath(new URL(".", import.meta.url)), "updater", "serve.py");
const PORT = 8765; // the endpoint compiled into the test builds
const WORK = resolve(process.env.TWINLEX_UPDATER_WORK ?? "/var/tmp/twinlex-updater"); // a disk, not tmpfs: the update file then crosses mounts like a real one
let server;

/** What the fake server promises for each spec file, and which build the spec runs. */
const SPECS = {
  "01-update-to-new-version": { mode: "ok" },
  "02-wrong-signature": { mode: "bad-sig" },
  "03-untrusted-key": { mode: "other-key" },
  "04-download-cut-halfway": { mode: "truncate" },
  "05-read-only-folder": { mode: "ok" },
  "06-older-version-offered": { mode: "downgrade" },
  "07-extracted-app-is-not-updated": { mode: "ok", run: "extracted" },
  "08-deb-install-is-offered-the-update": { mode: "real-shape", run: "deb" },
};

export const config = {
  ...base,
  specs: ["./updater/specs/*.spec.mjs"],

  beforeSession(_c, _caps, specs) {
    const name = specs[0].split("/").pop().replace(".spec.mjs", "");
    const scenario = SPECS[name] ?? { mode: "ok" };
    const env = makeEnv(name);
    process.env.E2E_HOME = env.home;
    rmSync(WORK, { recursive: true, force: true });
    mkdirSync(WORK, { recursive: true });
    const t1 = readdirSync(join(BUILDS, "t1")).find((f) => f.endsWith(".AppImage"));
    process.env.UPDATER_APPIMAGE = join(WORK, "Twinlex.AppImage");
    copyFileSync(join(BUILDS, "t1", t1), process.env.UPDATER_APPIMAGE);
    execFileSync("chmod", ["+x", process.env.UPDATER_APPIMAGE]);
    process.env.UPDATER_T2 = join(
      BUILDS,
      "t2",
      readdirSync(join(BUILDS, "t2")).find((f) => f.endsWith(".AppImage")),
    );
    process.env.UPDATER_BUILDS = BUILDS;
    let target = process.env.UPDATER_APPIMAGE;
    if (scenario.run === "extracted") {
      // The tree an AppImage unpacks to (what a packager or a curious user runs): no APPIMAGE, so the app must not try to update itself.
      execFileSync(target, ["--appimage-extract"], { cwd: WORK, stdio: "ignore" });
      target = join(WORK, "squashfs-root", "AppRun");
      process.env.UPDATER_BINARY = join(WORK, "squashfs-root", "usr", "bin", "app");
    } else if (scenario.run === "deb") {
      target = process.env.TWINLEX_UPDATER_DEB_BINARY ?? "/usr/bin/app"; // installed by the caller from builds/t1/*.deb
      process.env.UPDATER_BINARY = target;
    }
    writeLauncher(env.dirs, target);
    server = spawn("python3", [SERVE, BUILDS, String(PORT), scenario.mode], { stdio: "inherit" });
  },
  afterSession() {
    server?.kill();
    try {
      execFileSync("pkill", ["-f", WORK]);
    } catch {} // the relaunched app, if the update started one
  },
};
