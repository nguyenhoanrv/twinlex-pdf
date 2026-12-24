import { bodyText, checkForUpdate, sha, textAppears } from "./helpers.mjs";

/** The shared body of the "update must be refused" scenarios: the error is shown, the installed AppImage is untouched and the app still works. */
export function refusedUpdate() {
  it("refuses it with a clear message and leaves the running version alone", async () => {
    const before = sha(process.env.UPDATER_APPIMAGE);
    await checkForUpdate();
    await textAppears(/Có bản mới 0\.0\.2-t2/);
    await $("//button[normalize-space(.)='Cập nhật']").click();

    await textAppears(/Không cập nhật được/, 120_000, "no error message after the update failed");
    expect(sha(process.env.UPDATER_APPIMAGE)).toBe(before);
    // Still the t1 app, still interactive: the error dialog can be closed.
    await $("//button[normalize-space(.)='Đóng']").click();
    expect(await bodyText()).not.toContain("Có bản mới 0.0.2-t2");
  });
}
