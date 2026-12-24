import { openTranslatedSample } from "../helpers/reader.mjs";

describe("cross highlight", () => {
  it("clicking a paragraph of the source lights the matching paragraph of the translation", async () => {
    await openTranslatedSample();
    const span = await $(".textLayer span[role='presentation']");
    await span.waitForDisplayed();
    await span.click();

    await browser.waitUntil(() => browser.execute(() => document.querySelectorAll(".pt-layer .pt-active").length > 0), {
      timeout: 15_000,
      timeoutMsg: "no paragraph was lit after the click",
    });
    // The lit paragraph sits in each pane's own overlay: both panes have one.
    const lit = await browser.execute(() =>
      [...document.querySelectorAll(".pdfViewer")].map((v) => v.querySelectorAll(".pt-active").length),
    );
    expect(lit.filter((n) => n > 0).length).toBeGreaterThanOrEqual(2);
  });
});
