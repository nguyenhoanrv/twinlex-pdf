import { findFiles, readJson, until } from "../helpers/files.mjs";
import { openTranslatedSample, selectWordInSource } from "../helpers/reader.mjs";

describe("highlight and note", () => {
  it("saves a note on a selected word to notes.json and lists it in the sidebar", async () => {
    await openTranslatedSample();
    const bar = await selectWordInSource();
    await bar.waitForDisplayed({ timeout: 10_000 });
    await $("//button[contains(., 'Ghi chú')]").click();

    await $("textarea[placeholder='Có thể để trống']").setValue("ghi chú thử nghiệm Linux");
    await $("//button[contains(., 'Lưu ghi chú')]").click();

    await until(() => findFiles(process.env.E2E_HOME, "notes.json").length > 0, "notes.json was never written", 30_000);
    const notes = readJson(findFiles(process.env.E2E_HOME, "notes.json")[0]);
    expect(typeof notes.version).toBe("number");
    expect(JSON.stringify(notes)).toContain("ghi chú thử nghiệm Linux");

    await $("[role=tab][aria-label^='Highlight và ghi chú']").click(); // the sidebar tab (its label gains ", N mục" once there is a note)
    const list = await $("ul[aria-label='Highlight và ghi chú']");
    await list.waitForDisplayed({ timeout: 10_000 });
    expect(await list.getText()).toContain("ghi chú thử nghiệm Linux");
  });
});
