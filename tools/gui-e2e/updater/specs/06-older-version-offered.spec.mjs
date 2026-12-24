import { bodyText, checkForUpdate, sha, textAppears } from "../helpers.mjs";

describe("a manifest offering an older version", () => {
  it("is not an update: the app says it is up to date and installs nothing", async () => {
    const before = sha(process.env.UPDATER_APPIMAGE);
    await checkForUpdate();
    await textAppears(/Đã là bản mới nhất/, 60_000, "the app did not report it is up to date");
    expect(await bodyText()).not.toMatch(/Có bản mới/);
    expect(sha(process.env.UPDATER_APPIMAGE)).toBe(before);
  });
});
