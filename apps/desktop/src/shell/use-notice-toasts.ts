import { type Dispatch, useEffect, useRef } from "react";
import { type Action, type AppState, docJob } from "../state/store";
import { toasts as appToasts, type Toasts } from "../state/toasts";
import type { LogSnapshot } from "./log-dialog";

export const INSTALL_COMMAND = "uv tool install --from /đường/dẫn/tới/twinlex twinlex";
/** Scope of the "chưa tìm thấy lõi" toast: closed once the core is found. */
const CORE_SCOPE = "core-missing";

/**
 * The two files of an incrementally translated book are not from the same write (app or machine shut down abruptly while the core was
 * swapping files): the segment map may not match the PDF.
 */
export function bookRevMismatch(result: { book_rev?: number } | undefined, file: { book_rev?: number } | undefined): boolean {
  return !!result && !!file && (result.book_rev ?? 0) !== (file.book_rev ?? 0);
}

interface Handlers {
  onShowLog(snapshot: LogSnapshot): void;
  onOpenSettings(): void;
  /** Opens the Translate dialog (does not run directly). */
  onTranslate(): void;
}

/**
 * App notices as toasts (no more banner strip pushing the reading area): errors (with "Xem nhật ký" when a core log exists, not
 * auto-dismissed), plain notices, core not installed ("Mở Cài đặt"), segment map out of sync with the PDF ("Dịch lại…" opens the
 * Translate dialog). A translation without a segment map does not become a toast: the status button states "Làm sáng chéo đang tắt"
 * with the reason. Errors and notices already shown are cleared from state, so the same content shows again next time.
 */
export function useNoticeToasts(state: AppState, dispatch: Dispatch<Action>, handlers: Handlers, toasts: Toasts = appToasts): void {
  const latest = useRef(handlers);
  latest.current = handlers;

  const { error, notice, core, translation, parmap } = state;
  useEffect(() => {
    if (!error) return;
    const snapshot: LogSnapshot = { tail: error.tail, logPath: error.logPath };
    toasts.error(
      error.message,
      error.tail.length ? { action: { label: "Xem nhật ký", onClick: () => latest.current.onShowLog(snapshot) } } : {},
    );
    dispatch({ type: "dismiss_error" });
  }, [error, dispatch, toasts]);

  useEffect(() => {
    if (!notice) return;
    toasts.show(notice);
    dispatch({ type: "dismiss_notice" });
  }, [notice, dispatch, toasts]);

  useEffect(() => {
    if (core.status !== "missing") {
      toasts.closeScope(CORE_SCOPE);
      return;
    }
    toasts.closeScope(CORE_SCOPE);
    toasts.error("Chưa tìm thấy lõi dịch twinlex", {
      scope: CORE_SCOPE,
      description: `Bạn vẫn đọc được PDF, nhưng chưa dịch được. Cài lõi bằng lệnh ${INSTALL_COMMAND}, hoặc chọn lõi trong Cài đặt.${core.error ? ` Chi tiết: ${core.error}` : ""}`,
      action: { label: "Mở Cài đặt", onClick: () => latest.current.onOpenSettings() },
    });
  }, [core.status, core.error, toasts]);

  // Each warning once per translation (directory and write); the toast is tied to the directory, so switching documents closes it.
  const running = docJob(state) !== null;
  const outDir = translation?.result.out_dir ?? null;
  const shownRev = useRef<string | null>(null);
  const mismatch = !!translation && !running && parmap.status === "ready" && bookRevMismatch(translation.result, parmap.map?.file);
  useEffect(() => {
    if (!mismatch || !outDir || !translation) return;
    const key = `${outDir}#${translation.date}`;
    if (shownRev.current === key) return;
    shownRev.current = key;
    toasts.error("Bản dịch và bản đồ đoạn không cùng một lần ghi", {
      scope: outDir,
      description:
        "Có thể app bị tắt đột ngột lúc đang dịch thêm, nên làm sáng chéo có thể lệch. Hãy dịch lại để đồng bộ; trước đó chưa dịch thêm được.",
      action: { label: "Dịch lại…", onClick: () => latest.current.onTranslate() },
    });
  }, [mismatch, outDir, translation, toasts]);
}
