import { copyFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { findFiles } from "../helpers/files.mjs";
import { openTranslatedSample } from "../helpers/reader.mjs";

// The notes fixtures of the Rust tests: a version 1 file (highlights without a colour) and a file of a version this app does not know yet.
const FIXTURES =
  process.env.TWINLEX_E2E_FIXTURES ??
  join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "apps", "desktop", "src-tauri", "tests", "fixtures", "sidecar-versions");

async function reopenFromLibrary() {
  await browser.refresh(); // back to the library: opening the document again reads notes.json from disk
  const card = await $("//button[contains(., 'Sparse Routing') or contains(., 'text.pdf')]");
  await card.waitForClickable({ timeout: 30_000 });
  await card.click();
  await $("[role=tab][aria-label^='Highlight và ghi chú']").waitForDisplayed({ timeout: 30_000 });
}

describe("notes written by other versions", () => {
  before(openTranslatedSample); // one app session for both tests: the second only rewrites notes.json and reopens the document

  it("opens a version 1 notes.json and shows its highlights and note", async () => {
    const notes = join(dirname(findFiles(process.env.E2E_HOME, "result.json")[0]), "notes.json");
    copyFileSync(join(FIXTURES, "notes.v1.json"), notes);
    await reopenFromLibrary();
    await $("[role=tab][aria-label^='Highlight và ghi chú']").click();
    const list = await $("ul[aria-label='Highlight và ghi chú']");
    await list.waitForDisplayed({ timeout: 15_000 });
    expect(await list.getText()).toContain("ghi chú");
  });

  it("refuses a notes.json from a newer version with a message to update the app", async () => {
    const notes = join(dirname(findFiles(process.env.E2E_HOME, "result.json")[0]), "notes.json");
    writeFileSync(notes, JSON.stringify({ version: 99, highlights: [] }));
    await reopenFromLibrary();
    await browser.waitUntil(async () => /cập nhật/i.test(await browser.execute(() => document.body.innerText)), {
      timeout: 15_000,
      timeoutMsg: "no message asking to update the app",
    });
  });
});
