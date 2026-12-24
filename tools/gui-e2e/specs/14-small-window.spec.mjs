import { toLibrary } from "../helpers/app.mjs";

describe("smallest window", () => {
  it("keeps the library usable at the minimum size, with no sideways scroll", async () => {
    await toLibrary();
    await browser.setWindowSize(420, 560);
    await browser.waitUntil(async () => (await browser.execute(() => window.innerWidth)) <= 440, {
      timeoutMsg: "the window did not shrink",
    });
    const overflow = await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
    expect(await $("//button[contains(., 'Mở PDF')]").isDisplayed()).toBe(true);
  });
});
