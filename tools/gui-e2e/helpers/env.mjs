// Isolated environment of one spec: its own HOME and XDG directories, so no state leaks between specs, plus a launcher script that
// tauri-driver starts instead of the app itself (WebDriver cannot pass environment variables to the app).
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export const LAUNCHER = join(tmpdir(), "twinlex-e2e-launch.sh");

export function makeEnv(name) {
  const home = mkdtempSync(join(tmpdir(), `twinlex-e2e-${name}-`));
  const dirs = {
    HOME: home,
    XDG_CONFIG_HOME: join(home, ".config"),
    XDG_DATA_HOME: join(home, ".local/share"),
    XDG_CACHE_HOME: join(home, ".cache"),
  };
  for (const d of Object.values(dirs)) mkdirSync(d, { recursive: true });
  return { home, dirs };
}

/** Write the launcher: it exports the spec's environment and runs the AppImage (extracted, so no FUSE is needed). */
export function writeLauncher(dirs, appImage) {
  const exports = Object.entries(dirs)
    .map(([k, v]) => `export ${k}='${v}'`)
    .join("\n");
  writeFileSync(
    LAUNCHER,
    `#!/bin/bash\n${exports}\nexport APPIMAGE_EXTRACT_AND_RUN=1\nexport WEBKIT_DISABLE_COMPOSITING_MODE=1\nexec '${appImage}' "$@"\n`,
  );
  chmodSync(LAUNCHER, 0o755);
}
