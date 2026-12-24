import { toLibrary } from "./app.mjs";
import { findFiles, until } from "./files.mjs";
import { startTranslation } from "./translate.mjs";

/** Configure the stub model, translate the sample and wait until both panes show their pages. */
export async function openTranslatedSample() {
  await toLibrary();
  const pdf = await startTranslation();
  await until(() => findFiles(process.env.E2E_HOME, "result.json").length > 0, "the core wrote no result.json", 180_000);
  await until(
    () =>
      browser.execute(
        () =>
          document.querySelectorAll(".textLayer").length >= 2 &&
          [...document.querySelectorAll(".textLayer")].every((t) => t.children.length > 0),
      ),
    "both panes did not render their text",
    60_000,
  );
  return pdf;
}

/** Select a word of the source pane by double-clicking it (a real selection: the app's own mouseup handling runs). */
export async function selectWordInSource() {
  const span = await $(".textLayer span[role='presentation']");
  await span.waitForDisplayed();
  await span.doubleClick();
  return $("[aria-label='Thao tác với đoạn đã chọn']");
}
