import { accessSync, constants, copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { dropFiles, toLibrary } from "../helpers/app.mjs";
import { SAMPLES } from "../helpers/translate.mjs";

// A PDF on an external disk lives under /mnt, /media or /run/media: the fs scope of the app must allow reading it. The job makes
// /mnt/twinlex-e2e writable by the test user (TWINLEX_E2E_DISK); without it this spec has nothing to open and is skipped.
const DISK = process.env.TWINLEX_E2E_DISK ?? "/mnt/twinlex-e2e";
const writable = (() => {
  try {
    mkdirSync(DISK, { recursive: true });
    accessSync(DISK, constants.W_OK);
    return true;
  } catch {
    return false;
  }
})();

(writable ? describe : describe.skip)("PDF on an external disk", () => {
  it("opens a PDF under /mnt and draws its page", async () => {
    await toLibrary();
    const pdf = join(DISK, "on-disk.pdf");
    copyFileSync(join(SAMPLES, "text.pdf"), pdf);
    await dropFiles([pdf]);

    await $(".textLayer span[role='presentation']").waitForDisplayed({ timeout: 60_000 });
    const dark = await browser.execute(() => {
      const c = document.querySelector(".canvasWrapper canvas");
      const data = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
      let n = 0;
      for (let i = 0; i < data.length; i += 4) if (data[i] < 128) n++;
      return n;
    });
    expect(dark).toBeGreaterThan(500);
  });
});
