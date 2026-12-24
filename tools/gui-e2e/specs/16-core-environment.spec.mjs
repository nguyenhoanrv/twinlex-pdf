import { readFileSync } from "node:fs";
import { toLibrary } from "../helpers/app.mjs";
import { until } from "../helpers/files.mjs";
import { SLOW_STUB_BASE } from "../helpers/stub.mjs";
import { coreProcesses, startTranslation } from "../helpers/translate.mjs";

// What AppRun puts in the app's environment must not reach the core: its own Python and libraries would load the AppImage's.
const LEAKED = /^(LD_LIBRARY_PATH|APPDIR|APPIMAGE|ARGV0|OWD|GTK_.*|GIO_.*|GDK_.*|GSETTINGS_.*|WEBKIT_.*|GST_.*)$/;

describe("environment of the core", () => {
  it("does not inherit the AppImage's variables while it translates", async () => {
    await toLibrary(SLOW_STUB_BASE);
    await startTranslation();
    await until(() => coreProcesses().length > 0, "the core never started", 60_000);

    // The core starts a few short-lived helper processes before the translation itself: read the environment of whichever
    // is still there instead of trusting the first pid found.
    let names = [];
    await until(
      () => {
        for (const pid of coreProcesses()) {
          try {
            names = readFileSync(`/proc/${pid}/environ`, "utf8")
              .split("\0")
              .filter(Boolean)
              .map((kv) => kv.split("=")[0]);
            if (names.length) return true;
          } catch {
            // exited between pgrep and read
          }
        }
        return false;
      },
      "could not read the environment of a core process",
      30_000,
    );
    expect(names.filter((n) => LEAKED.test(n))).toEqual([]);
    expect(names).toContain("TWINLEX_APPIMAGE"); // the marker that replaces APPIMAGE for the core
  });
});
