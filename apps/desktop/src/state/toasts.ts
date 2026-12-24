// The app's toasts, wrapping `sonner` (the limit on toasts shown at once is <Toaster>'s `visibleToasts`; there is no queueing here).
//
// - Each toast carries a `scope`: the translation folder (`outDir`) or a job id. Changing documents (`setDocument`) closes the old document's toasts:
//   their Undo button holds a closure over the old document's store and must not be pressable any more.
// - Undo returns a `boolean` (or a Promise): `false`, a throw or a rejection shows an error toast. Error toasts do not auto-dismiss.
// - Several consecutive deletes (same kind, same scope, previous toast still showing) merge into one "Đã xóa N … · Hoàn tác" toast; Undo restores
//   all of them, newest first.
import type { ReactNode } from "react";
import { toast as sonner } from "sonner";

export type ToastId = string | number;

/** The part of `sonner` the app uses (tests replace it with a fake). */
export interface ToastData {
  id: ToastId;
  description?: ReactNode;
  duration?: number;
  action?: { label: ReactNode; onClick: (event: React.MouseEvent<HTMLButtonElement, MouseEvent>) => void };
  onDismiss?: () => void;
  onAutoClose?: () => void;
}

export interface ToastApi {
  show(message: string, data: ToastData): ToastId;
  error(message: string, data: ToastData): ToastId;
  dismiss(id: ToastId): void;
}

const sonnerApi: ToastApi = {
  show: (message, data) => sonner(message, data),
  error: (message, data) => sonner.error(message, data),
  dismiss: (id) => void sonner.dismiss(id),
};

/** Undo one operation: true if it was restored. */
export type Undo = () => boolean | Promise<boolean>;

export interface ToastOptions {
  /** `outDir` of the document or a job id; without it the toast belongs to no document (changing documents does not close it). */
  scope?: string | null;
  description?: string;
  /** Add an Undo button. */
  undo?: Undo;
  /** Another action button (e.g. "Mở Cài đặt"); dropped when `undo` is present. */
  action?: { label: string; onClick: () => void };
}

export const UNDO_LABEL = "Hoàn tác";

export interface Toasts {
  show(message: string, options?: ToastOptions): ToastId;
  /** Error toast: does not auto-dismiss. */
  error(message: string, options?: ToastOptions): ToastId;
  /** "Đã xóa N {noun}" with Undo; consecutive deletes with the same `noun` and `scope` merge into one toast. */
  deleted(noun: string, undo: Undo, scope?: string | null): ToastId;
  /** Close every toast of `scope`. */
  closeScope(scope: string): void;
  /** The open document changed (`outDir`, null when back at the Library): close the previous document's toasts. */
  setDocument(scope: string | null): void;
}

export function createToasts(api: ToastApi = sonnerApi): Toasts {
  const scopes = new Map<ToastId, string>();
  let current: string | null = null;
  let seq = 0;
  let deleting: { id: ToastId; noun: string; scope: string | null; undos: Undo[] } | null = null;

  const forget = (id: ToastId) => {
    scopes.delete(id);
    if (deleting?.id === id) deleting = null;
  };
  const register = (id: ToastId, scope: string | null | undefined) => {
    if (scope) scopes.set(id, scope);
  };
  const lifecycle = (id: ToastId) => ({ id, onDismiss: () => forget(id), onAutoClose: () => forget(id) });

  async function attempt(undo: Undo): Promise<boolean> {
    try {
      return (await undo()) === true;
    } catch (e) {
      console.warn("Hoàn tác lỗi:", e);
      return false;
    }
  }

  function error(message: string, options: ToastOptions = {}): ToastId {
    const id = `toast-${seq++}`;
    register(id, options.scope);
    return api.error(message, {
      ...lifecycle(id),
      description: options.description,
      duration: Number.POSITIVE_INFINITY,
      action: actionOf(message, options),
    });
  }

  function actionOf(message: string, options: ToastOptions): ToastData["action"] {
    const { undo } = options;
    if (undo)
      return {
        label: UNDO_LABEL,
        onClick: () => {
          void attempt(undo).then((ok) => ok || error(`Không hoàn tác được: ${message}`, { scope: options.scope }));
        },
      };
    return options.action ? { label: options.action.label, onClick: () => options.action!.onClick() } : undefined;
  }

  function show(message: string, options: ToastOptions = {}): ToastId {
    const id = `toast-${seq++}`;
    register(id, options.scope);
    return api.show(message, { ...lifecycle(id), description: options.description, action: actionOf(message, options) });
  }

  function deleted(noun: string, undo: Undo, scope: string | null = null): ToastId {
    if (!deleting || deleting.noun !== noun || deleting.scope !== scope) {
      deleting = { id: `toast-${seq++}`, noun, scope, undos: [] };
      register(deleting.id, scope);
    }
    const group = deleting;
    group.undos.push(undo);
    const message = `Đã xóa ${group.undos.length} ${noun}`;
    const undoAll: Undo = async () => {
      deleting = deleting === group ? null : deleting;
      const results: boolean[] = [];
      for (const u of [...group.undos].reverse()) results.push(await attempt(u));
      return results.every(Boolean);
    };
    return api.show(message, { ...lifecycle(group.id), action: actionOf(message, { scope, undo: undoAll }) });
  }

  function closeScope(scope: string): void {
    for (const [id, s] of [...scopes]) {
      if (s !== scope) continue;
      api.dismiss(id);
      forget(id);
    }
  }

  function setDocument(scope: string | null): void {
    if (current && current !== scope) closeScope(current);
    current = scope;
  }

  return { show, error, deleted, closeScope, setDocument };
}

/** The app's shared toast. */
export const toasts = createToasts();
