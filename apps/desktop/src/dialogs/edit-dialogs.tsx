// The Edit translation dialog, Review before rebuild, and Review-pass changes of the open document, plus the paths between them: saving an edit makes the
// "Xem và dựng lại" toast open the preview dialog; "Dựng lại · N" in the title bar also opens the preview dialog instead of rebuilding right away.
import { readTextFile } from "@tauri-apps/plugin-fs";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { type GlossaryRow, parseGlossary } from "../pdf/glossary-csv";
import type { useReading } from "../reader/use-reading";
import type { Controller } from "../state/controller";
import { sameSourceCount } from "../state/edits";
import { docJob, editsLocked } from "../state/store";
import { toasts as appToasts, type Toasts } from "../state/toasts";
import { loadReview as loadReviewFile, type ReviewEntry } from "../translate/sidecar";
import { EditParagraphDialog } from "./edit-paragraph-dialog";
import { cancelChanges, paragraphLabel, type RebuildItem, rebuildItems, summarize, termsIn } from "./rebuild-plan";
import { RebuildPreviewDialog } from "./rebuild-preview-dialog";
import { ReviewChangesDialog } from "./review-changes-dialog";
import { modelInUse } from "./translate-parts";

/** Why editing is locked while the core is running on the open document. */
export const EDITS_LOCKED = "Tài liệu này đang được dịch; chờ xong rồi sửa.";

const none = () => () => undefined;
const NO_TERMS = { status: "loading" as const, items: [], error: null };

/** Glossary of pass 0 (`<name>.glossary.csv`) when `path` is not null; a read failure counts as empty. */
function useBaseGlossary(path: string | null): GlossaryRow[] | null {
  const [rows, setRows] = useState<{ path: string; rows: GlossaryRow[] } | null>(null);
  useEffect(() => {
    if (!path) return;
    let current = true;
    readTextFile(path)
      .then((text) => current && setRows({ path, rows: parseGlossary(text) }))
      .catch((error) => {
        console.warn("Không đọc được bảng thuật ngữ:", error);
        if (current) setRows({ path, rows: [] });
      });
    return () => {
      current = false;
    };
  }, [path]);
  return path && rows?.path === path ? rows.rows : null;
}

export interface EditDialogs {
  /** Open "Xem lại trước khi dựng lại" (Review before rebuild). */
  openRebuild(): void;
  /** Open "Các chỗ lượt soát đã sửa" (Review-pass changes). */
  openReview(): void;
  element: ReactNode;
}

interface Options {
  /** "Tới đoạn": jump to the paragraph on the translation side. */
  onGo(paragraphId: string): void;
  loadReview?(outDir: string): Promise<ReviewEntry[]>;
  toasts?: Toasts;
}

export function useEditDialogs(
  controller: Controller,
  reading: ReturnType<typeof useReading>,
  { onGo, loadReview = loadReviewFile, toasts = appToasts }: Options,
): EditDialogs {
  const { state, overrides, userGlossary, baseline } = controller;
  const latest = useRef(state);
  latest.current = state;
  const outDir = state.translation?.result.out_dir ?? null;
  const map = state.parmap.map;
  const [rebuildKey, setRebuildKey] = useState<number | null>(null);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [review, setReview] = useState<{ entries: ReviewEntry[]; loading: boolean }>({ entries: [], loading: false });

  // document changed: close the dialogs of the old document
  useEffect(() => {
    setRebuildKey(null);
    setReviewOpen(false);
  }, [outDir]);

  const locked = editsLocked(state)
    ? EDITS_LOCKED
    : reading.overrides.status === "broken"
      ? (reading.overrides.error ?? "Không đọc được overrides.json.")
      : null;
  const terms = useSyncExternalStore(userGlossary?.subscribe ?? none, userGlossary?.getSnapshot ?? (() => NO_TERMS));
  const base = useBaseGlossary(rebuildKey !== null || reading.editParagraph ? (state.translation?.result.glossary ?? null) : null);
  const history = state.runStats?.runs;
  const input = useMemo(
    () => ({ history: history ?? [], model: modelInUse(state.settings, state.envCheck), review: !state.settings.noReview }),
    [history, state.settings, state.envCheck],
  );
  const items = useMemo(
    () => rebuildItems(map, reading.pending, reading.overrides.items, terms.items, baseline, base),
    [map, reading.pending, reading.overrides.items, terms.items, baseline, base],
  );
  const summarizeSelected = useCallback(
    (selected: readonly RebuildItem[]) => summarize(map, selected, reading.overrides.items, input),
    [map, reading.overrides.items, input],
  );

  const openRebuild = useCallback(() => setRebuildKey(Date.now()), []);
  const openReview = useCallback(() => setReviewOpen(true), []);

  useEffect(() => {
    if (!reviewOpen || !outDir) return;
    let current = true;
    setReview({ entries: [], loading: true });
    loadReview(outDir)
      .then((entries) => current && setReview({ entries, loading: false }))
      .catch((error) => {
        if (!current) return;
        setReview({ entries: [], loading: false });
        toasts.error("Không đọc được nhật ký lượt soát (review.jsonl)", { scope: outDir, description: String(error) });
      });
    return () => {
      current = false;
    };
  }, [reviewOpen, outDir, loadReview, toasts]);

  /** Preview dialog footer button pressed: cancel the edits of unchecked items (Undo toast, locked once the core has started), rebuild the items still checked. */
  const confirm = (keep: RebuildItem[], drop: RebuildItem[]) => {
    setRebuildKey(null);
    const undo =
      drop.length && overrides && userGlossary ? cancelChanges(drop, { overrides, glossary: userGlossary }, baseline, base) : null;
    const guarded = undo && (() => docJob(latest.current) === null && undo());
    if (keep.length) {
      void controller.rebuild(summarizeSelected(keep).estimate);
      if (guarded)
        toasts.show(`Đã hủy ${drop.length} chỗ sửa`, {
          scope: outDir,
          description: "Hoàn tác được tới khi lõi bắt đầu dựng lại.",
          undo: guarded,
        });
    } else if (guarded) toasts.show("Đã hủy mọi chỗ sửa", { scope: outDir, description: "Trang giữ nguyên bản máy dịch.", undo: guarded });
  };

  const editing = reading.editParagraph;
  const element = (
    <>
      {editing && overrides && (
        <EditParagraphDialog
          key={editing.id}
          paragraph={editing}
          label={paragraphLabel(map, editing)}
          current={reading.overrides.items.find((o) => o.id === editing.id) ?? null}
          rejected={reading.rejected.get(editing.id) ?? null}
          sameSource={sameSourceCount(map, editing)}
          terms={termsIn(editing.src_raw, base ?? [], terms.items)}
          locked={locked}
          onSave={(text) => overrides.save(editing, text)}
          onSaved={() =>
            toasts.show("Đã lưu chỗ sửa. Chữ mới đang hiện trên trang; dựng lại để ghi vào file PDF.", {
              scope: outDir,
              action: { label: "Xem và dựng lại", onClick: openRebuild },
            })
          }
          onRestore={() => overrides.restore(editing.id)}
          onClose={reading.closeEditor}
          onRebuild={() => void controller.rebuild(summarizeSelected(items).estimate)}
        />
      )}
      {rebuildKey !== null && (
        <RebuildPreviewDialog
          key={rebuildKey}
          open
          items={items}
          map={map}
          summarize={summarizeSelected}
          locked={editsLocked(state) ? EDITS_LOCKED : null}
          onConfirm={confirm}
          onClose={() => setRebuildKey(null)}
        />
      )}
      <ReviewChangesDialog
        open={reviewOpen}
        map={map}
        entries={review.entries}
        loading={review.loading}
        onGo={(id) => {
          setReviewOpen(false);
          onGo(id);
        }}
        onClose={() => setReviewOpen(false)}
      />
    </>
  );
  return { openRebuild, openReview, element };
}
