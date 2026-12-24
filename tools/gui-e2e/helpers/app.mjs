import { configureModel } from "./configure-model.mjs";

/** Get past the first-run screens to the library, with the stub model configured. */
export async function toLibrary(base) {
  await configureModel(base);
  await $("//button[contains(., 'Sang bước dịch thử')]").click();
  await $("//button[contains(., 'Bỏ qua')]").click();
  await $("//button[contains(., 'Mở PDF')]").waitForDisplayed();
}

/**
 * Drop files onto the window. WebDriver cannot make GTK deliver a real drag-and-drop of a file, so this emits the event Tauri's own
 * window layer would emit (`tauri://drag-drop`) through the same event bus the app listens on; what happens after the event (the
 * app's handling) is the real code. The native file dialog and a real drag are checked by hand in the real-machine phase.
 */
export async function dropFiles(paths) {
  await browser.execute(
    (p) =>
      window.__TAURI_INTERNALS__.invoke("plugin:event|emit", {
        event: "tauri://drag-drop",
        payload: { paths: p, position: { x: 100, y: 100 } },
      }),
    paths,
  );
}
