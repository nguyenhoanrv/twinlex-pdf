import { useCallback, useEffect, useRef, useState } from "react";
import type { NotesStore } from "../state/notes";
import { toasts } from "../state/toasts";
import { type DocNotes, listAllNotes } from "../translate/library-api";
import { type Highlight, loadNotes, saveNotes } from "../translate/sidecar";

export interface AllNotes {
  docs: DocNotes[];
  loading: boolean;
  count: number;
  /** Deletes one highlight, with Undo. */
  remove(doc: DocNotes, highlight: Highlight): void;
}

/**
 * The highlights of the whole library, read again every time `active` turns on or `version` changes. A document that is open has its own
 * `NotesStore` holding the data, so changes to it go through the store; any other document is read, changed and written, one change at a time.
 */
export function useAllNotes(active: boolean, version: unknown, open: NotesStore | null): AllNotes {
  const [docs, setDocs] = useState<DocNotes[]>([]);
  const [loading, setLoading] = useState(true);
  const writes = useRef<Promise<unknown>>(Promise.resolve());

  // `version` is what says the list on disk may have changed
  useEffect(() => {
    if (!active) return;
    let alive = true;
    // wait for our own writes, so a list read right after a delete does not bring the highlight back
    void writes.current
      .then(listAllNotes)
      .then((list) => alive && setDocs(Array.isArray(list) ? list : []))
      .catch((error) => alive && toasts.error("Không đọc được ghi chú của thư viện", { description: String(error) }))
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [active, version]);

  /** Change the highlights of one document on disk and on screen. Resolves true when saved. */
  const change = useCallback((outDir: string, edit: (list: Highlight[]) => Highlight[]): Promise<boolean> => {
    const show = () => setDocs((all) => all.map((d) => (d.out_dir === outDir ? { ...d, highlights: edit(d.highlights) } : d)));
    const done = writes.current.then(async () => {
      const file = await loadNotes(outDir);
      await saveNotes(outDir, { version: 2, highlights: edit(file.highlights) });
      show();
      return true;
    });
    writes.current = done.catch((error) => toasts.error("Không lưu được ghi chú", { description: String(error) }));
    return done.catch(() => false);
  }, []);

  const remove = useCallback(
    (doc: DocNotes, highlight: Highlight) => {
      const index = doc.highlights.findIndex((h) => h.id === highlight.id);
      const without = (list: Highlight[]) => list.filter((h) => h.id !== highlight.id);
      const restore = (list: Highlight[]) => [...without(list).slice(0, index), highlight, ...without(list).slice(index)];
      if (open?.outDir === doc.out_dir) {
        open.remove(highlight.id);
        setDocs((all) => all.map((d) => (d.out_dir === doc.out_dir ? { ...d, highlights: without(d.highlights) } : d)));
        toasts.deleted("highlight", () => open.reinstate(highlight, index), doc.out_dir);
        return;
      }
      void change(doc.out_dir, without).then((saved) => {
        if (saved) toasts.deleted("highlight", () => change(doc.out_dir, restore));
      });
    },
    [change, open],
  );

  return { docs, loading, remove, count: docs.reduce((n, d) => n + d.highlights.length, 0) };
}
