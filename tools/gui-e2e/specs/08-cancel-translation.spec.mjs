import { toLibrary } from "../helpers/app.mjs";
import { findFiles, readJson, until } from "../helpers/files.mjs";
import { SLOW_STUB_BASE } from "../helpers/stub.mjs";
import { coreProcesses, startTranslation } from "../helpers/translate.mjs";

describe("cancel a translation", () => {
  it("stops the core and leaves no child process behind", async () => {
    await toLibrary(SLOW_STUB_BASE); // the slow stub answers after 4 s, so the translation is still running when we cancel
    await startTranslation();

    await until(() => coreProcesses().length > 0, "the core never started", 60_000);

    // The progress button in the title bar opens the job's panel, where the stop button is.
    await $("//button[contains(., 'Đang dịch')]").click();
    const stop = await $("//button[contains(., 'Dừng')]");
    await stop.waitForClickable({ timeout: 30_000 });
    await stop.click();
    // Stopping a job that has cost money asks to press again.
    const again = await $("//button[contains(., 'Bấm lần nữa để dừng')]");
    if (await again.isExisting()) await again.click();

    await until(() => coreProcesses().length === 0, `core processes still alive: ${coreProcesses().join(",")}`, 15_000);

    // A cancelled run is never presented as a finished translation.
    for (const file of findFiles(process.env.E2E_HOME, "result.json")) expect(readJson(file).status).not.toBe("ok");
  });
});
