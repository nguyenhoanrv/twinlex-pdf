import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { toLibrary } from "../helpers/app.mjs";
import { until } from "../helpers/files.mjs";
import { SLOW_STUB_BASE } from "../helpers/stub.mjs";
import { coreProcesses, startTranslation } from "../helpers/translate.mjs";

const appProcesses = () => {
  try {
    return execFileSync("pgrep", ["-f", "twinlex-e2e-launch|Twinlex.AppImage|/usr/bin/app"], { encoding: "utf8" })
      .split("\n")
      .filter(Boolean);
  } catch {
    return [];
  }
};

describe("close the window while translating", () => {
  it("ends the app and the whole core process tree, nothing is left running", async () => {
    await toLibrary(SLOW_STUB_BASE);
    await startTranslation();
    await until(() => coreProcesses().length > 0, "the core never started", 60_000);

    // Press the window's X: a close request delivered like a window manager does (WebDriver's own "close window" ends
    // the session without ever reaching the app's close handler).
    execFileSync("python3", [join(dirname(fileURLToPath(import.meta.url)), "..", "helpers", "close-window.py")]);

    await until(() => coreProcesses().length === 0, `core processes still alive: ${coreProcesses().join(",")}`, 20_000);
    await until(() => appProcesses().length === 0, `app processes still alive: ${appProcesses().join(",")}`, 20_000);
  });
});
