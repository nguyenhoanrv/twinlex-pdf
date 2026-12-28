import { AlertCircle, AlertTriangle, CheckCircle2, Languages, RotateCcw } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import type { ParagraphMap } from "../../pdf/parmap";
import type { Reader } from "../../pdf/reader";
import { isFinishedPhase } from "../../state/queue";
import { type AppState, docJob, docWaiting, useAppState } from "../../state/store";
import type { TranslateResult } from "../../translate/client";
import { loadReview, type ReviewEntry } from "../../translate/sidecar";
import { PanelBody, PanelHead, PanelNote } from "./panel";
import { CostCard, DetailsCard, PassesCard, ReportCard, ReviewCard, SourcesCard } from "./report-cards";
import { reportOf } from "./report-data";

/** One "Cần kiểm tra" (needs checking) item: a manual edit rejected by the core, or a review-pass fix rejected by the guard (draft kept). */
export interface CheckItem {
  key: string;
  kind: "override" | "review";
  paragraphId: string | null;
  /** The paragraph's page; null when the paragraph is no longer in the map. */
  page: number | null;
  title: string;
  detail: string;
}

/** Items needing checking, sorted by page. Uses only data the core provides: `override_rejected` and the `rejected` lines of `review.jsonl`. */
export function checkItems(map: ParagraphMap | null, rejected: ReadonlyMap<string, string>, review: readonly ReviewEntry[]): CheckItem[] {
  const items: CheckItem[] = [];
  for (const [id, reason] of rejected) {
    items.push({
      key: `o:${id}`,
      kind: "override",
      paragraphId: id,
      page: map?.byId(id)?.page ?? null,
      title: "Chỗ sửa tay bị lõi từ chối",
      detail: reason,
    });
  }
  const byKey = new Map<string, string>();
  for (const p of map?.file.paragraphs ?? []) if (!byKey.has(p.source_key)) byKey.set(p.source_key, p.id);
  for (const r of review) {
    if (r.status !== "rejected") continue;
    const id = byKey.get(r.source_key) ?? null;
    items.push({
      key: `r:${r.run_id}:${r.source_key}`,
      kind: "review",
      paragraphId: id,
      page: id ? (map?.byId(id)?.page ?? null) : null,
      title: "Lượt soát bị chốt chặn từ chối",
      detail: r.reason ? `Giữ bản nháp: ${r.reason}` : "Giữ bản nháp của lượt dịch.",
    });
  }
  return items.sort((a, b) => (a.page ?? Number.POSITIVE_INFINITY) - (b.page ?? Number.POSITIVE_INFINITY));
}

/** `review.jsonl` of the open translation (re-read when a new run appears); a read error counts as empty and logs a warning. */
export function useReview(result: TranslateResult | null, load: (outDir: string) => Promise<ReviewEntry[]> = loadReview): ReviewEntry[] {
  const [entries, setEntries] = useState<ReviewEntry[]>([]);
  const outDir = result?.out_dir ?? null;
  const runKey = result?.run_ids.join(",") ?? "";
  useEffect(() => {
    setEntries([]);
    if (!outDir) return;
    let current = true;
    load(outDir)
      .then((rows) => current && setEntries(rows))
      .catch((error) => console.warn("Không đọc được review.jsonl:", error));
    return () => {
      current = false;
    };
  }, [outDir, runKey, load]);
  return entries;
}

/** A document without a translation: translating, queued, failed, or not translated. */
function pendingState(state: AppState): { kind: "running" | "waiting" | "error" | "new"; jobId: string | null } {
  if (docJob(state)) return { kind: "running", jobId: null };
  if (docWaiting(state)) return { kind: "waiting", jobId: null };
  const failed = [...state.queue.jobs]
    .reverse()
    .find((j) => j.pdf === state.doc?.path && isFinishedPhase(j.phase) && (j.phase === "error" || j.phase === "cancelled"));
  return failed ? { kind: "error", jobId: failed.id } : { kind: "new", jobId: null };
}

const PENDING_TEXT = {
  running: "Tài liệu đang được dịch. Số liệu hiện ở đây khi dịch xong.",
  waiting: "Tài liệu đang chờ dịch trong hàng đợi.",
  error: "Lần dịch trước bị dừng giữa chừng nên chưa có đủ số liệu.",
  new: "Dịch tài liệu để xem chỗ cần kiểm tra, các chỗ lượt soát đã sửa và chi phí.",
};

interface Props {
  reader: Reader | null;
  map: ParagraphMap | null;
  rejected: ReadonlyMap<string, string>;
  review: readonly ReviewEntry[];
  onTranslate(): void;
  onRetry(jobId: string): void;
  /** Opens the dialog of review-pass fixes; without it the button is hidden. */
  onOpenReview?(): void;
}

/** Translation tab: items to check, cost and time, the passes and the runs of the open translation. */
export function ReportTab({ reader, map, rejected, review, onTranslate, onRetry, onOpenReview }: Props) {
  const state = useAppState();
  const { translation, runStats } = state;
  const items = useMemo(() => checkItems(map, rejected, review), [map, rejected, review]);
  const report = useMemo(
    () => (translation ? reportOf(translation.result, runStats?.runs ?? null, review) : null),
    [translation, runStats, review],
  );

  if (!translation || !report) {
    const pending = pendingState(state);
    return (
      <>
        <PanelHead title="Bản dịch" />
        <PanelBody>
          <PanelNote>{PENDING_TEXT[pending.kind]}</PanelNote>
          {pending.kind === "new" && (
            <Button size="sm" className="mt-3" onClick={onTranslate}>
              <Languages />
              Dịch…
            </Button>
          )}
          {pending.kind === "error" && pending.jobId && (
            <Button size="sm" className="mt-3" onClick={() => onRetry(pending.jobId!)}>
              <RotateCcw />
              Thử lại
            </Button>
          )}
        </PanelBody>
      </>
    );
  }

  const go = (item: CheckItem) => {
    if (!reader || item.page === null) return;
    if (item.paragraphId && reader.overlay.revealParagraph(item.paragraphId)) return;
    reader.goToPage(item.page);
    reader.overlay.flashPage(item.page);
  };
  return (
    <>
      <PanelHead title="Bản dịch" />
      <PanelBody className="flex flex-col gap-3 pt-1">
        {items.length === 0 ? (
          <p className="flex items-center gap-2 rounded-lg bg-success/10 px-3 py-2 text-sm">
            <CheckCircle2 className="size-4 shrink-0 text-success" />
            Không có gì cần kiểm tra.
          </p>
        ) : (
          <ReportCard
            title="Cần kiểm tra"
            aside={
              <span className="inline-grid h-5 min-w-5 place-items-center rounded-full bg-warning/20 px-1.5 font-semibold text-warning">
                {items.length}
              </span>
            }
          >
            <ul className="-mx-1.5 flex flex-col" aria-label="Các mục cần kiểm tra">
              {items.map((item) => (
                <li key={item.key}>
                  <button
                    type="button"
                    className="grid w-full grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-2 rounded-md p-1.5 text-left text-sm hover:bg-accent disabled:opacity-60 disabled:hover:bg-transparent"
                    disabled={item.page === null}
                    onClick={() => go(item)}
                  >
                    {item.kind === "override" ? (
                      <AlertCircle className="mt-0.5 size-4 text-destructive" />
                    ) : (
                      <AlertTriangle className="mt-0.5 size-4 text-warning" />
                    )}
                    <span>
                      {item.title}
                      <small className="mt-0.5 block text-[13px] text-muted-foreground">{item.detail}</small>
                    </span>
                    <span className="text-xs font-semibold whitespace-nowrap text-muted-foreground tabular-nums">
                      {item.page === null ? "—" : `Tr. ${item.page}`}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </ReportCard>
        )}
        <CostCard report={report} date={translation.date} />
        <PassesCard report={report} />
        {!report.reviewOff && <ReviewCard report={report} onOpenReview={onOpenReview} />}
        {report.sources && <SourcesCard sources={report.sources} many={report.runs.length > 1} />}
        <DetailsCard report={report} />
      </PanelBody>
    </>
  );
}
