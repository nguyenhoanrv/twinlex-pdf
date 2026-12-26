import type { OverrideEntry, OverridesStore } from "../state/edits";
import { toasts as appToasts, type ToastId, type Toasts } from "../state/toasts";

/**
 * "Bỏ chỗ sửa" (drop edit) for a rejected paragraph: drops the edit and shows a toast with Undo. Undo restores exactly the old entry,
 * unless the core has started rebuilding or translating this document (`locked`: the core read the edits when it started, restoring
 * now would diverge from the PDF being built), in which case it reports that undo is not possible.
 * The toast carries `scope` (the translation folder): changing documents closes it, so Undo no longer touches the old document's store.
 */
export function discardOverride(
  store: Pick<OverridesStore, "get" | "restore" | "reinstate">,
  id: string,
  locked: () => boolean,
  scope: string | null,
  toasts: Toasts = appToasts,
): ToastId | null {
  const entry: OverrideEntry | null = store.get(id);
  if (!entry || !store.restore(id)) return null;
  return toasts.show("Đã bỏ chỗ sửa", {
    scope,
    description: "Đoạn này giữ bản máy dịch.",
    undo: () => !locked() && store.reinstate(entry),
  });
}
