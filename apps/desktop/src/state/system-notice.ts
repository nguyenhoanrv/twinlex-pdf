// A notification of the operating system, for work that ends while the user is in another app. Failing to send one (no notification service
// on Linux, a Windows build that is not installed) is not worth an error: the toast in the app is still there.
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";

let denied = false;

/** True once the system has refused notifications in this session. */
export const notificationsDenied = (): boolean => denied;

/** Sends `title` only while the window is not in front. Permission is asked for the first time one is needed. */
export async function notifyOutside(title: string, body: string): Promise<void> {
  if (document.hasFocus()) return;
  try {
    let granted = await isPermissionGranted();
    if (!granted) granted = (await requestPermission()) === "granted";
    denied = !granted;
    if (granted) sendNotification({ title, body });
  } catch (error) {
    console.warn("Không gửi được thông báo của máy:", error);
  }
}
