// App self-update: check GitHub Releases through the Tauri updater, download, then install and relaunch. The flow lives here, free of UI, so it
// can be tested with fake services.
//
// idle → checking → available | upToDate | error; available → downloading → installing → (relaunch).
// A translation running blocks the install (the install replaces the app and would kill the core process); the write queues are flushed first.
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type DownloadEvent } from "@tauri-apps/plugin-updater";
import { useCallback, useEffect, useRef, useState } from "react";

/** The part of the plugin's `Update` the flow uses (the real object satisfies it). */
export interface UpdateHandle {
  version: string;
  date?: string;
  body?: string;
  download(onEvent?: (event: DownloadEvent) => void): Promise<void>;
  install(): Promise<void>;
}

export interface UpdateServices {
  check(): Promise<UpdateHandle | null>;
  /** This install can update itself in place (Rust `updates_supported`: false for a `.deb` or a directory extracted from an AppImage). Omitted: yes. */
  supported?(): Promise<boolean>;
  relaunch(): Promise<void>;
  currentVersion(): Promise<string>;
}

export const appUpdateServices: UpdateServices = {
  check: () => check(),
  supported: () => invoke<boolean>("updates_supported"),
  relaunch,
  currentVersion: getVersion,
};

export const UNSUPPORTED_MESSAGE = "Bản cài này không tự cập nhật. Hãy tải bản mới ở trang Releases rồi cài lại.";

/** The plugin finds no manifest entry for this package type (a build with no updater artifact): say so plainly instead of showing the raw error. */
function friendly(error: unknown): string {
  const text = String(error);
  return /TargetsNotFound|target.*not found|None of the fallback platforms/i.test(text) ? UNSUPPORTED_MESSAGE : text;
}

export type UpdateState =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "upToDate" }
  | { kind: "unsupported" }
  | { kind: "error"; message: string }
  | { kind: "available"; version: string; date?: string; notes?: string; warning?: string }
  | { kind: "downloading"; version: string; downloaded: number; total: number | null }
  | { kind: "installing"; version: string };

export interface AppUpdate {
  state: UpdateState;
  currentVersion: string | null;
  /** The update dialog is open (the user pressed "Xem" on the toast or found an update by hand). */
  dialogOpen: boolean;
  /** `silent`: a failure is only logged (the check at startup must never bother the user). */
  check(options?: { silent?: boolean }): Promise<void>;
  install(): Promise<void>;
  closeDialog(): void;
  openDialog(): void;
}

export interface UpdateDeps {
  /** A translation is running. */
  isBusy(): boolean;
  /** Finish every pending write to disk. */
  flush(): Promise<void>;
  /** A new version was found by the startup check (the app shows a non-blocking toast). */
  onAvailable?(version: string, openDialog: () => void): void;
  services?: UpdateServices;
  /** Delay of the check at startup; `null` turns it off. */
  startupDelayMs?: number | null;
}

const BUSY_MESSAGE = "Đang dịch: hãy đợi xong hoặc hủy rồi cập nhật.";

export function useAppUpdate({ isBusy, flush, onAvailable, services = appUpdateServices, startupDelayMs = 5000 }: UpdateDeps): AppUpdate {
  const [state, setState] = useState<UpdateState>({ kind: "idle" });
  const [dialogOpen, setDialogOpen] = useState(false);
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const handle = useRef<UpdateHandle | null>(null);
  const downloaded = useRef(false);
  const busyNow = useRef(false);
  const latest = useRef({ isBusy, flush, onAvailable, services });
  latest.current = { isBusy, flush, onAvailable, services };

  useEffect(() => {
    let stale = false;
    services.currentVersion().then(
      (v) => stale || setCurrentVersion(v),
      () => undefined,
    );
    return () => {
      stale = true;
    };
  }, [services]);

  const runCheck = useCallback(async ({ silent = false }: { silent?: boolean } = {}) => {
    if (busyNow.current) return;
    busyNow.current = true;
    setState({ kind: "checking" });
    try {
      if ((await latest.current.services.supported?.()) === false) {
        handle.current = null;
        setState(silent ? { kind: "idle" } : { kind: "unsupported" });
        return;
      }
      const found = await latest.current.services.check();
      if (!found) {
        handle.current = null;
        setState({ kind: "upToDate" });
        return;
      }
      if (handle.current?.version !== found.version) downloaded.current = false;
      handle.current = found;
      setState({ kind: "available", version: found.version, date: found.date, notes: found.body });
      if (silent) latest.current.onAvailable?.(found.version, () => setDialogOpen(true));
      else setDialogOpen(true);
    } catch (error) {
      if (silent) {
        console.warn("Không kiểm tra được cập nhật:", error);
        setState({ kind: "idle" });
      } else {
        setState({
          kind: "error",
          message: friendly(error) === UNSUPPORTED_MESSAGE ? UNSUPPORTED_MESSAGE : `Không kiểm tra được cập nhật: ${String(error)}`,
        });
      }
    } finally {
      busyNow.current = false;
    }
  }, []);

  useEffect(() => {
    if (startupDelayMs === null) return;
    const timer = setTimeout(() => void runCheck({ silent: true }), startupDelayMs);
    return () => clearTimeout(timer);
  }, [runCheck, startupDelayMs]);

  const install = useCallback(async () => {
    const update = handle.current;
    if (!update || busyNow.current) return;
    const { version } = update;
    const blocked = (warning: string) => setState({ kind: "available", version, date: update.date, notes: update.body, warning });
    if (latest.current.isBusy()) return blocked(BUSY_MESSAGE);
    busyNow.current = true;
    try {
      if (!downloaded.current) {
        let total: number | null = null;
        let got = 0;
        setState({ kind: "downloading", version, downloaded: 0, total });
        await update.download((event) => {
          if (event.event === "Started") total = event.data.contentLength ?? null;
          else if (event.event === "Progress") got += event.data.chunkLength;
          setState({ kind: "downloading", version, downloaded: got, total });
        });
        downloaded.current = true;
      }
      // A translation may have started during the download: stop here, the downloaded file is kept for the next try.
      if (latest.current.isBusy()) return blocked(BUSY_MESSAGE);
      setState({ kind: "installing", version });
      await latest.current.flush();
      if (latest.current.isBusy()) return blocked(BUSY_MESSAGE);
      await update.install();
      await latest.current.services.relaunch();
    } catch (error) {
      downloaded.current = false;
      setState({
        kind: "error",
        message: friendly(error) === UNSUPPORTED_MESSAGE ? UNSUPPORTED_MESSAGE : `Không cập nhật được: ${String(error)}`,
      });
    } finally {
      busyNow.current = false;
    }
  }, []);

  const closeDialog = useCallback(() => setDialogOpen(false), []);
  const openDialog = useCallback(() => setDialogOpen(true), []);
  return { state, currentVersion, dialogOpen, check: runCheck, install, closeDialog, openDialog };
}
