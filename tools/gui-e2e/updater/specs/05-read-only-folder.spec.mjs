import { execFileSync } from "node:child_process";
import { dirname } from "node:path";
import { checkForUpdate, restartToUpdate, sha, startDownload, textAppears } from "../helpers.mjs";

// root ignores file modes, so the folder is made unwritable with the immutable attribute instead (ext4); a normal user just loses write permission.
function lock(dir) {
  if (process.getuid() === 0) execFileSync("chattr", ["+i", dir]);
  else execFileSync("chmod", ["a-w", dir]);
}
function unlock(dir) {
  if (process.getuid() === 0) execFileSync("chattr", ["-i", dir]);
  else execFileSync("chmod", ["u+w", dir]);
}

describe("an AppImage in a folder that cannot be written", () => {
  const dir = dirname(process.env.UPDATER_APPIMAGE);
  after(() => unlock(dir));

  it("reports the failure and the running app is not damaged", async () => {
    const before = sha(process.env.UPDATER_APPIMAGE);
    await checkForUpdate();
    await textAppears(/Có bản mới 0\.0\.2-t2/);
    lock(dir); // after the app started: only the replacement is blocked
    await startDownload();
    await restartToUpdate();
    await textAppears(/Không cập nhật được/, 120_000, "no error message when the folder cannot be written");
    expect(sha(process.env.UPDATER_APPIMAGE)).toBe(before);
  });
});
