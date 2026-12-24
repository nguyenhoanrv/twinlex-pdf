import { readFileSync } from "node:fs";
import { findFiles, until } from "../helpers/files.mjs";
import { openTranslatedSample } from "../helpers/reader.mjs";

describe("edit a paragraph and rebuild", () => {
  it("keeps a hand edit of the translation and rebuilds the PDF with it", async () => {
    await openTranslatedSample();

    // Select a word of the TRANSLATED pane (the second text layer) to get the edit button. The text layer re-renders while
    // the pages settle, so a span found a moment ago can be stale: look it up again on every attempt.
    await browser.waitUntil(
      async () => {
        try {
          const span = await $("(//div[contains(@class,'textLayer')])[2]//span[@role='presentation']");
          await span.doubleClick();
          const edit = await $("//button[contains(., 'Sửa')]");
          if (!(await edit.isExisting())) return false;
          await edit.click();
          return true;
        } catch {
          return false;
        }
      },
      { timeout: 60_000, interval: 500, timeoutMsg: "could not open the editor from a selection in the translated pane" },
    );

    const editor = await $(".cm-content");
    await editor.waitForDisplayed({ timeout: 15_000 });
    await editor.click();
    await browser.keys(["Control", "End"]);
    await browser.keys(" sửa tay trên Linux");

    await $("//button[contains(., 'Lưu và dựng lại')]").click();

    // With several edits pending the app first shows a preview to confirm; with one it rebuilds at once.
    const confirm = await $("//button[starts-with(normalize-space(.), 'Dựng lại') and contains(., 'mục')]");
    if (await confirm.isExisting()) await confirm.click();

    // The edit is stored next to the translation and survives the rebuild.
    await until(() => findFiles(process.env.E2E_HOME, "overrides.json").length > 0, "overrides.json was never written", 60_000);
    expect(readFileSync(findFiles(process.env.E2E_HOME, "overrides.json")[0], "utf8")).toContain("sửa tay trên Linux");

    await browser.waitUntil(async () => (await browser.execute(() => document.body.innerText)).includes("sửa tay trên Linux"), {
      timeout: 120_000,
      timeoutMsg: "the rebuilt translation does not show the edited text",
    });
  });
});
