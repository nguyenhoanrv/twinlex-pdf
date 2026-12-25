import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { remote } from "webdriverio";
import { toLibrary } from "../helpers/app.mjs";
import { LAUNCHER } from "../helpers/env.mjs";
import { until } from "../helpers/files.mjs";

export const sha = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");

/** Past the first-run screens (the stub model is configured), then the manual "Kiểm tra cập nhật" in Settings. */
export async function checkForUpdate() {
  await toLibrary();
  await browser.keys(["Control", ","]);
  const button = await $("//button[contains(., 'Kiểm tra cập nhật')]");
  await button.waitForClickable({ timeout: 30_000 });
  await button.click();
}

/** In the update dialog: start the download. */
export async function startDownload() {
  await $("//button[normalize-space(.)='Tải bản mới']").click();
}

/** The download is finished: nothing is installed until this button is pressed. */
export async function restartToUpdate() {
  const button = await $("//div[@data-slot='dialog-footer']//button[normalize-space(.)='Khởi động lại để cập nhật']");
  await button.waitForClickable({ timeout: 180_000, timeoutMsg: "the download never became ready to install" });
  await button.click();
}

export const bodyText = () => browser.execute(() => document.body.innerText);

export async function textAppears(re, timeout = 60_000, why = `no text matching ${re}`) {
  await browser.waitUntil(async () => re.test(await bodyText()), { timeout, timeoutMsg: why });
}

/** The processes running the copy of the AppImage the spec updates (the relaunched app after a successful update). */
export const appProcesses = () => {
  try {
    return execFileSync("pgrep", ["-f", process.env.UPDATER_APPIMAGE], { encoding: "utf8" }).split("\n").filter(Boolean);
  } catch {
    return [];
  }
};

/** Stop whatever the update relaunched, then open the app again in a new WebDriver session and read the version Settings shows. */
export async function versionAfterRestart() {
  try {
    execFileSync("pkill", ["-f", process.env.UPDATER_APPIMAGE.replace(/[.]/g, "[.]")], { stdio: "ignore" });
  } catch {
    // nothing was left running
  }
  await until(() => appProcesses().length === 0, "the app did not stop", 30_000);
  // tauri-driver serves one session at a time: end the old one (its app is gone) and start the next from the same launcher.
  await browser.deleteSession().catch(() => {});
  const session = await remote({
    hostname: "127.0.0.1",
    port: 4444,
    path: "/",
    logLevel: "error",
    capabilities: { "tauri:options": { application: LAUNCHER } },
  });
  try {
    await (await session.$("button[aria-label='Cài đặt']")).click();
    const version = await session.$("//b[starts-with(normalize-space(.), 'Phiên bản')]");
    await version.waitForExist({ timeout: 60_000 });
    return (await version.getText()).replace("Phiên bản", "").trim();
  } finally {
    await session.deleteSession().catch(() => {});
  }
}
