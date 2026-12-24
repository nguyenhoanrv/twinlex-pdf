import { bodyText, checkForUpdate, sha, textAppears } from "../helpers.mjs";

describe("an install that cannot update itself (the unpacked AppImage tree, or the .deb)", () => {
  it("does not start an update and its executable is not overwritten", async () => {
    const before = sha(process.env.UPDATER_BINARY);
    await checkForUpdate();
    await textAppears(/không tự cập nhật/, 60_000, "the app did not say this install cannot update itself");
    const text = await bodyText();
    expect(text).not.toMatch(/Có bản mới|TargetsNotFound|pkexec/);
    expect(sha(process.env.UPDATER_BINARY)).toBe(before);
  });
});
