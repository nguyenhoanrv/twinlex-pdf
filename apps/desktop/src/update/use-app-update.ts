// App self-update: check GitHub Releases through the Tauri updater, download in the background once the user asks, install and relaunch when the
// user asks again. The flow lives here, free of UI, so it can be tested with fake services.
//
// idle → checking → available | upToDate | unsupported | error; available → downloading → ready → installing → (relaunch).
//
// - Nothing is downloaded and the app is never restarted without a press of a button.
// - The downloaded package belongs to one `UpdateHandle` (the plugin keeps the bytes on that object), so no check may replace the handle while
//   it is downloading or holds a package.
// - A queued or running translation blocks the install (it replaces the app and would kill the core process); pending writes are flushed first.
import { getVersion } from "@tauri-apps/api/app";
import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { check, type DownloadEvent, type Update } from "@tauri-apps/plugin-updater";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { appUpdateStorage, type PendingUpdate, type UpdateStorage } from "./update-storage";
import {
  describeProblem,
  downloadSize,
  isMissingTarget,
  percentOf,
  type UnsupportedReason,
  type UpdateProblem,
  type UpdateSupport,
} from "./update-text";

/** The part of the plugin's `Update` the flow uses (the real object satisfies it). */
export interface UpdateHandle {
  version: string;
  date?: string;
  body?: string;
  rawJson?: Record<string, unknown>;
  /** Whether this release is already saved on disk, from an earlier run of the app. */
  cached(): Promise<boolean>;
  download(onEvent?: (event: DownloadEvent) => void): Promise<void>;
  install(): Promise<void>;
  /** Frees the handle on the Rust side. */
  close(): Promise<void>;
}

export interface UpdateServices {
  check(): Promise<UpdateHandle | null>;
  /** Whether this install can update itself in place. */
  support(): Promise<UpdateSupport>;
  relaunch(): Promise<void>;
  /** Removes saved packages: nothing newer is announced. */
  clearDownloads(): Promise<void>;
  /** Bring the window to the front (the app was restarted in the background). */
  focus(): Promise<void>;
  currentVersion(): Promise<string>;
  storage: UpdateStorage;
}

/** The plugin's `Update`, with its package saved on disk by our own commands instead of held in memory. */
function savedUpdate(update: Update): UpdateHandle {
  const { rid, version, date, body, rawJson } = update;
  return {
    version,
    date,
    body,
    rawJson,
    cached: () => invoke<boolean>("cached_update", { rid }),
    download(onEvent) {
      const channel = new Channel<DownloadEvent>();
      if (onEvent) channel.onmessage = onEvent;
      return invoke("download_update", { rid, onEvent: channel });
    },
    install: () => invoke("install_update", { rid }),
    close: () => update.close(),
  };
}

export const appUpdateServices: UpdateServices = {
  check: async () => {
    const update = await check();
    return update && savedUpdate(update);
  },
  support: () => invoke<UpdateSupport>("update_support"),
  relaunch: () => invoke("restart_app"),
  clearDownloads: () => invoke("clear_update_packages"),
  focus: () => getCurrentWindow().setFocus(),
  currentVersion: getVersion,
  storage: appUpdateStorage,
};

interface Release {
  version: string;
  date?: string;
  notes?: string;
  /** Download size in bytes; null when the release does not say. */
  size: number | null;
  /** Installing asks for an administrator password (a Linux `.deb`). */
  needsPassword?: boolean;
}

export type UpdateState =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "upToDate" }
  | { kind: "unsupported"; reason: UnsupportedReason }
  | ({ kind: "error" /** The step that failed, which "Thử lại" repeats. */; step: "check" | "download" | "install" } & UpdateProblem)
  | ({ kind: "available" } & Release)
  | { kind: "downloading"; version: string; downloaded: number; total: number | null }
  | ({ kind: "ready" } & Release)
  | { kind: "installing"; version: string; needsPassword?: boolean };

/** Things worth telling the user while the dialog is closed (the app shows them as toasts). */
export type UpdateNews =
  | { kind: "available"; version: string }
  | { kind: "ready"; version: string }
  | { kind: "failed"; message: string }
  /** First start after an update. */
  | { kind: "updated"; version: string }
  /** The app restarted for an update but is still the old version (the Windows installer was cancelled). */
  | { kind: "incomplete"; version: string };

export interface CheckOptions {
  /** A background check: failures are only logged, nothing opens. */
  silent?: boolean;
  /** Open the dialog at once and show the check there (the app menu), not only when a version is found. */
  dialog?: boolean;
}

/** Functions that never change, for components that must not re-render with the download progress. */
export interface UpdateActions {
  check(options?: CheckOptions): Promise<void>;
  download(): Promise<void>;
  /** Install the downloaded package and restart. */
  restart(): Promise<void>;
  /** Repeat the step that failed. */
  retry(): Promise<void>;
  openDialog(): void;
  closeDialog(): void;
  openWhatsNew(): void;
  closeWhatsNew(): void;
}

export interface AppUpdate extends UpdateActions {
  state: UpdateState;
  currentVersion: string | null;
  dialogOpen: boolean;
  /** A translation is queued or running: the restart has to wait. */
  busy: boolean;
  /** Version and notes of the update just installed, for "Có gì mới"; null when there was none. */
  whatsNew: { version: string; notes: string; open: boolean } | null;
}

export interface UpdateDeps {
  /** A translation is queued or running. */
  busy: boolean;
  /** Finish every pending write to disk. */
  flush(): Promise<void>;
  /** Path of the open document, or null. */
  currentDoc?(): string | null;
  /** After an update: the document that was open before it. */
  onResume?(doc: string): void;
  onNews?(news: UpdateNews, actions: UpdateActions): void;
  services?: UpdateServices;
  /** Delay of the check at startup; `null` turns every automatic check off. */
  startupDelayMs?: number | null;
  /** Time between automatic checks while the app stays open. */
  intervalMs?: number;
}

const SIX_HOURS = 6 * 60 * 60 * 1000;
const STEP_MB = 1024 * 1024;

const ignore = (what: string) => (error: unknown) => console.warn(what, error);

export function useAppUpdate({
  busy,
  flush,
  currentDoc,
  onResume,
  onNews,
  services = appUpdateServices,
  startupDelayMs = 5000,
  intervalMs = SIX_HOURS,
}: UpdateDeps): AppUpdate {
  const [state, setShown] = useState<UpdateState>({ kind: "idle" });
  const [dialogOpen, setDialogShown] = useState(false);
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const [whatsNew, setWhatsNew] = useState<AppUpdate["whatsNew"]>(null);
  const deps = useRef({ busy, flush, currentDoc, onResume, onNews, services });
  deps.current = { busy, flush, currentDoc, onResume, onNews, services };

  // The async steps below read the state between awaits, so it is also kept in refs, always written together with the React state.
  const now = useRef<{ state: UpdateState; dialogOpen: boolean }>({ state: { kind: "idle" }, dialogOpen: false });
  const setState = useCallback((next: UpdateState) => {
    now.current.state = next;
    setShown(next);
  }, []);
  const setDialogOpen = useCallback((open: boolean) => {
    now.current.dialogOpen = open;
    setDialogShown(open);
  }, []);

  const handle = useRef<UpdateHandle | null>(null);
  /** This install is a `.deb`, as the last check found it. */
  const deb = useRef(false);
  /** The check in flight; a manual check during a silent one takes it over instead of being dropped. */
  const checking = useRef<{ silent: boolean; done: Promise<void> } | null>(null);
  /** The package is installed and only the relaunch is missing. */
  const installed = useRef(false);
  /** The user has already been told that this download is ready. */
  const readyTold = useRef(false);

  const actions = useMemo<UpdateActions>(() => {
    const release = (update: UpdateHandle): Release => ({
      version: update.version,
      date: update.date,
      notes: update.body,
      size: downloadSize(update.rawJson, undefined, deb.current),
      needsPassword: deb.current,
    });
    const holdsPackage = () => {
      const { state: s } = now.current;
      return s.kind === "downloading" || s.kind === "ready" || s.kind === "installing" || (s.kind === "error" && s.step === "install");
    };
    const fail = (step: "check" | "download" | "install", error: unknown) => {
      console.warn(`Cập nhật lỗi ở bước ${step}:`, error);
      const problem = describeProblem(error);
      setState({ kind: "error", step, ...problem });
      if (step === "download" && !now.current.dialogOpen) news({ kind: "failed", message: problem.message });
    };
    const news = (item: UpdateNews) => deps.current.onNews?.(item, api);

    const runCheck = async (mode: { silent: boolean }) => {
      const { services: svc } = deps.current;
      const before = now.current.state;
      try {
        const support = await svc.support();
        if (support !== "supported" && support !== "supportedDeb") {
          if (!mode.silent) setState({ kind: "unsupported", reason: support });
          return;
        }
        deb.current = support === "supportedDeb";
        const found = await svc.check();
        const saved =
          found !== null &&
          (await found.cached().catch((error) => {
            console.warn("Không đọc được gói cập nhật đã tải:", error);
            return false;
          }));
        // The user started the download of the known version while this check was running: that one stays.
        if (holdsPackage()) {
          void found?.close().catch(ignore("Không giải phóng được bản cập nhật:"));
          return;
        }
        const old = handle.current;
        handle.current = found;
        void old?.close().catch(ignore("Không giải phóng được bản cập nhật:"));
        if (!found) {
          setState({ kind: "upToDate" });
          void svc.clearDownloads().catch(ignore("Không xóa được gói cập nhật cũ:"));
          return;
        }
        // Downloaded before the app was quit: only the restart is left.
        if (saved) readyTold.current = false;
        setState({ kind: saved ? "ready" : "available", ...release(found) });
        if (!mode.silent) {
          setDialogOpen(true);
          return;
        }
        if (saved) return; // the "ready" toast says it
        // One toast per version; after that the title bar button is enough.
        const told = await svc.storage.announced().catch(() => null);
        if (told === found.version) return;
        news({ kind: "available", version: found.version });
        await svc.storage.setAnnounced(found.version).catch(ignore("Không ghi được update.json:"));
      } catch (error) {
        if (holdsPackage()) return;
        if (!mode.silent) {
          if (isMissingTarget(error)) setState({ kind: "unsupported", reason: "notSelfUpdating" });
          else fail("check", error);
          return;
        }
        console.warn("Không kiểm tra được cập nhật:", error);
        setState(before);
      }
    };

    const api: UpdateActions = {
      async check({ silent = false, dialog = false } = {}) {
        const { state: s } = now.current;
        if (holdsPackage()) {
          if (!silent) setDialogOpen(true);
          return;
        }
        // A background check never touches what the user is looking at, nor a failure they have not dealt with.
        if (silent && (now.current.dialogOpen || (s.kind === "error" && s.step !== "check"))) return;
        if (!silent) {
          if (dialog) setDialogOpen(true);
          setState({ kind: "checking" });
        }
        if (checking.current) {
          if (!silent) checking.current.silent = false;
          return checking.current.done;
        }
        const mode = { silent, done: Promise.resolve() };
        checking.current = mode;
        mode.done = runCheck(mode).finally(() => {
          checking.current = null;
        });
        return mode.done;
      },

      async download() {
        const update = handle.current;
        if (!update || holdsPackage()) return;
        const { version } = update;
        readyTold.current = false;
        let total: number | null = null;
        let got = 0;
        let shown = -1;
        setState({ kind: "downloading", version, downloaded: 0, total });
        try {
          await update.download((event) => {
            if (event.event === "Started") total = event.data.contentLength ?? null;
            else if (event.event === "Progress") got += event.data.chunkLength;
            else return;
            // Thousands of chunks arrive: only a visible change (one percent, or one MB when the size is unknown) reaches React.
            const step = percentOf(got, total) ?? Math.floor(got / STEP_MB);
            if (step === shown) return;
            shown = step;
            setState({ kind: "downloading", version, downloaded: got, total });
          });
          setState({ kind: "ready", ...release(update) });
        } catch (error) {
          fail("download", error);
        }
      },

      async restart() {
        const update = handle.current;
        const { state: s } = now.current;
        if (!update || !(s.kind === "ready" || (s.kind === "error" && s.step === "install"))) return;
        // The dialog is modal: it shows the progress and keeps new work from starting.
        setDialogOpen(true);
        const ready = () => setState({ kind: "ready", ...release(update) });
        if (deps.current.busy) return ready();
        setState({ kind: "installing", version: update.version, needsPassword: deb.current });
        const { services: svc } = deps.current;
        try {
          if (!installed.current) {
            await deps.current.flush();
            if (deps.current.busy) return ready();
            const pending: PendingUpdate = {
              from: await svc.currentVersion(),
              version: update.version,
              notes: update.body ?? null,
              doc: deps.current.currentDoc?.() ?? null,
            };
            // Only "Có gì mới" and reopening the document depend on this record: failing to write it must not stop the update.
            await svc.storage.setPending(pending).catch(ignore("Không ghi được update.json:"));
            await update.install();
            installed.current = true;
          }
          await svc.relaunch();
        } catch (error) {
          let lost = false;
          if (!installed.current) {
            await svc.storage.clearPending().catch(ignore("Không ghi được update.json:"));
            // Without the saved package (cache cleared, file damaged) installing again cannot work: "Thử lại" downloads it again.
            lost = !(await update.cached().catch(() => false));
          }
          fail(lost ? "download" : "install", error);
        }
      },

      async retry() {
        const { state: s } = now.current;
        if (s.kind !== "error") return;
        if (s.step === "install") return api.restart();
        if (s.step === "download") return api.download();
        return api.check({ dialog: now.current.dialogOpen });
      },

      openDialog: () => setDialogOpen(true),
      closeDialog: () => setDialogOpen(false),
      openWhatsNew: () => setWhatsNew((w) => w && { ...w, open: true }),
      closeWhatsNew: () => setWhatsNew((w) => w && { ...w, open: false }),
    };
    return api;
  }, [setState, setDialogOpen]);

  useEffect(() => {
    if (startupDelayMs === null) return;
    const silent = () => void actions.check({ silent: true });
    const first = setTimeout(silent, startupDelayMs);
    const again = setInterval(silent, intervalMs);
    return () => {
      clearTimeout(first);
      clearInterval(again);
    };
  }, [actions, startupDelayMs, intervalMs]);

  // First start after an update: say how it went and hand back the document that was open.
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void (async () => {
      const { services: svc } = deps.current;
      const version = await svc.currentVersion();
      setCurrentVersion(version);
      const pending = await svc.storage.takePending();
      if (!pending) return;
      await svc.focus().catch(ignore("Không đưa được cửa sổ lên trước:"));
      if (pending.doc) deps.current.onResume?.(pending.doc);
      if (version === pending.version) {
        if (pending.notes) setWhatsNew({ version, notes: pending.notes, open: false });
        deps.current.onNews?.({ kind: "updated", version }, actions);
      } else if (version === pending.from) {
        deps.current.onNews?.({ kind: "incomplete", version: pending.version }, actions);
      }
    })().catch(ignore("Không đọc được trạng thái cập nhật:"));
  }, [actions]);

  // The download is ready: tell the user once, but not over the open dialog (which says it) and not in the middle of a translation.
  const readyVersion = state.kind === "ready" ? state.version : null;
  useEffect(() => {
    if (!readyVersion || busy || readyTold.current) return;
    readyTold.current = true;
    if (!dialogOpen) deps.current.onNews?.({ kind: "ready", version: readyVersion }, actions);
  }, [readyVersion, busy, dialogOpen, actions]);

  return useMemo(
    () => ({ ...actions, state, currentVersion, dialogOpen, busy, whatsNew }),
    [actions, state, currentVersion, dialogOpen, busy, whatsNew],
  );
}
