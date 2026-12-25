import { toLibrary } from "../helpers/app.mjs";

describe("keyboard shortcuts on Linux", () => {
  before(() => toLibrary());

  it("Ctrl+, opens the settings", async () => {
    await browser.keys(["Control", ","]);
    const dialog = await $("[role=dialog]");
    await dialog.waitForDisplayed({ timeout: 10_000 });
    expect(await dialog.getText()).toContain("Cài đặt");
    // WebKitGTK sizes a fit-content dialog from the body's flex basis: with a 0% basis only the body's padding is left visible.
    const bodyHeight = await browser.execute(() => document.querySelector("[data-testid=settings-body]").clientHeight);
    expect(bodyHeight).toBeGreaterThan(200);
    await browser.keys("Escape");
    await dialog.waitForDisplayed({ reverse: true, timeout: 10_000 });
  });

  it("Ctrl+/ lists the shortcuts with Ctrl, never the Mac symbols", async () => {
    await browser.keys(["Control", "/"]);
    const dialog = await $("[role=dialog]");
    await dialog.waitForDisplayed({ timeout: 10_000 });
    const text = await dialog.getText();
    expect(text).toContain("Ctrl");
    expect(text).not.toMatch(/[⌘⇧⌥]/);
  });
});
