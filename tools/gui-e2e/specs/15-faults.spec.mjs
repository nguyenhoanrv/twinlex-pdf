import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { dropFiles, toLibrary } from "../helpers/app.mjs";

describe("faults", () => {
  it("a file that is not a PDF gives a clear Vietnamese error and the app stays usable", async () => {
    await toLibrary();
    const broken = join(process.env.E2E_HOME, "hong.pdf");
    writeFileSync(broken, "this is not a pdf at all");
    await dropFiles([broken]);

    // The reader reports it in Vietnamese ("Không mở được <file>: ...") and stays interactive: the translate button is still there.
    await browser.waitUntil(async () => (await browser.execute(() => document.body.innerText)).includes("Không mở được"), {
      timeout: 30_000,
      timeoutMsg: "no error message after dropping a broken PDF",
    });
    expect(await $("//button[normalize-space(.)='Dịch']").isDisplayed()).toBe(true);
  });
});
