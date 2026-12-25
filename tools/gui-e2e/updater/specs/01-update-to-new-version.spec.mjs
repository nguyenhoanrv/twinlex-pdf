import { existsSync } from "node:fs";
import { findFiles, until } from "../../helpers/files.mjs";
import { checkForUpdate, restartToUpdate, sha, startDownload, textAppears, versionAfterRestart } from "../helpers.mjs";

describe("update from t1 to t2", () => {
  it("finds the new version, downloads it, replaces the AppImage, restarts as t2 and keeps the data", async () => {
    const t2 = sha(process.env.UPDATER_T2);
    expect(sha(process.env.UPDATER_APPIMAGE)).not.toBe(t2);

    await checkForUpdate();
    await textAppears(/Có bản mới 0\.0\.2-t2/, 60_000, "the update dialog never offered 0.0.2-t2");
    await textAppears(/Bản thử cập nhật Linux/, 5_000, "the release notes are not shown");
    const before = sha(process.env.UPDATER_APPIMAGE);
    await startDownload();
    await textAppears(/Bản 0\.0\.2-t2 đã sẵn sàng/, 180_000, "the download never finished");
    expect(sha(process.env.UPDATER_APPIMAGE)).toBe(before); // downloaded, but nothing is installed before the user restarts
    await restartToUpdate();

    // The app replaces its own file and restarts: the WebDriver session ends with the old process, so the proof is on disk and in a new session.
    await until(() => sha(process.env.UPDATER_APPIMAGE) === t2, "the AppImage on disk never became the t2 build", 180_000);
    expect(existsSync(process.env.UPDATER_APPIMAGE)).toBe(true);

    expect(await versionAfterRestart()).toBe("0.0.2-t2");
    // What the first run saved (the model settings) is still there after the update.
    expect(findFiles(process.env.E2E_HOME, "model.env").length).toBeGreaterThan(0);
  });
});
