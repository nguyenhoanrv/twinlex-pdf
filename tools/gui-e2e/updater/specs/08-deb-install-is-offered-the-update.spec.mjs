import { bodyText, checkForUpdate, sha, textAppears } from "../helpers.mjs";

// Installing asks for an administrator password, which WebDriver cannot type: that step is checked by hand on a real machine.
describe("the .deb install", () => {
  it("is offered the new version and changes nothing before a press", async () => {
    const before = sha(process.env.UPDATER_BINARY);
    await checkForUpdate();
    await textAppears(/Có bản mới/, 60_000, "the app did not offer the new version");
    expect(await bodyText()).not.toMatch(/không tự cập nhật|TargetsNotFound/);
    expect(sha(process.env.UPDATER_BINARY)).toBe(before);
  });
});
