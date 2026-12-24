import { cn } from "cn";
import { AlertCircle, AlertTriangle, CheckCircle2, ChevronDown, Languages, RotateCcw } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import type { ParagraphMap } from "../../pdf/parmap";
import type { Reader } from "../../pdf/reader";
import { formatDate } from "../../state/library";
import { isFinishedPhase } from "../../state/queue";
import { costRows, formatDuration, formatUsd, summarizeCost } from "../../state/run-cost";
import { summarizeRuns } from "../../state/run-stats";
import { type AppState, docJob, docWaiting, useAppState } from "../../state/store";
import type { PassName, TranslateResult } from "../../translate/client";
import { planText } from "../../translate/plans";
import { loadReview, type ReviewEntry, type RunRecord } from "../../translate/sidecar";
import { PanelBody, PanelHead, PanelNote } from "./panel";

const PASS_LABELS: Record<PassName, string> = { glossary: "Rút thuật ngữ", draft: "Dịch nháp", review: "Soát" };
const PASSES: PassName[] = ["glossary", "draft", "review"];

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

export interface PassCost {
  pass: PassName;
  label: string;
  /** null when the price is unknown. */
  usd: number | null;
  /** Paid by a plan: there is no price. */
  plan: boolean;
  calls: number;
}

/** Figures for the Translation tab. */
export interface TranslationReport {
  model: string | null;
  /** Duration of the first translation run (seconds); null when unknown. */
  elapsed: number | null;
  /** Cost of the three passes of this translation's first run. */
  passes: PassCost[];
  /** Total cost of all runs of the document (including failed, cancelled, rebuild and append runs); null when unknown. */
  totalUsd: number | null;
  runs: number;
  unpricedRuns: number;
  /** Runs paid by a plan. */
  planRuns: number;
  /** Paragraphs the review pass reviewed and fixed (across runs that still contribute to the translation); null when there are no figures. */
  reviewed: number | null;
  changed: number | null;
  /** Review-pass paragraphs rejected by the guard. */
  reviewRejected: number;
  reviewOff: boolean;
}

const byStart = (a: RunRecord, b: RunRecord) => a.started_at.localeCompare(b.started_at);

/** Merges `result.json` with the document's run log (`runs.jsonl`); without the log, the figures of `result.json` are used. */
export function reportOf(result: TranslateResult, runs: readonly RunRecord[] | null, review: readonly ReviewEntry[]): TranslationReport {
  const docRuns = (runs ?? []).filter((r) => r.out_dir === result.out_dir).sort(byStart);
  const current = docRuns.filter((r) => result.run_ids.includes(r.run_id));
  const first = current.find((r) => r.kind !== "rebuild") ?? current[0] ?? null;
  const reviewRejected = review.filter((r) => r.status === "rejected").length;
  let passes: PassCost[];
  if (first) {
    passes = summarizeRuns([first]).passes.map((p) => ({
      pass: p.pass,
      label: PASS_LABELS[p.pass],
      usd: p.unpricedRuns ? null : p.usd,
      plan: p.planRuns > 0,
      calls: p.calls,
    }));
  } else {
    const usage = result.first_run?.usage ?? result.usage ?? {};
    passes = PASSES.map((pass) => ({
      pass,
      label: PASS_LABELS[pass],
      usd: usage[pass]?.cost_usd ?? (usage[pass] ? null : 0),
      plan: usage[pass]?.billing === "plan",
      calls: usage[pass]?.calls ?? 0,
    }));
  }
  const total = docRuns.length ? summarizeRuns(docRuns).total : null;
  const used = current.length ? summarizeRuns(current).total : null;
  const stats = result.proxy_stats;
  const priced = typeof result.cost_usd === "number";
  return {
    model: first?.model ?? result.first_run?.model ?? result.model ?? null,
    elapsed: first
      ? Math.max(0, (Date.parse(first.finished_at) - Date.parse(first.started_at)) / 1000) || null
      : (result.first_run?.elapsed_s ?? result.elapsed_s ?? null),
    passes,
    totalUsd: total ? (total.unpricedRuns + total.planRuns === total.runs ? null : total.usd) : priced ? (result.cost_usd as number) : null,
    runs: total?.runs ?? 1,
    unpricedRuns: total?.unpricedRuns ?? (priced || result.billing === "plan" ? 0 : 1),
    planRuns: total?.planRuns ?? (!priced && result.billing === "plan" ? 1 : 0),
    reviewed: used ? used.reviewedItems : (stats?.reviewed_items ?? null),
    changed: used ? used.changedItems : (stats?.changed_items ?? null),
    reviewRejected,
    reviewOff: result.review_model === null,
  };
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

const percent = new Intl.NumberFormat("vi-VN", { maximumFractionDigits: 1 });
const usdOrUnknown = (usd: number | null) => (usd === null ? "chưa rõ giá" : formatUsd(usd));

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

/** Translation tab: items to check, review pass, cost and time of the open translation. */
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
  const { result } = translation;
  const summary = summarizeCost(result);
  const rows = costRows(result);
  return (
    <>
      <PanelHead title="Bản dịch" />
      <PanelBody className="divide-y">
        <section className="flex flex-col gap-2 py-3" aria-labelledby="report-check">
          <h3 id="report-check" className="flex items-center justify-between text-[13px] font-semibold text-muted-foreground">
            Cần kiểm tra
            <span
              className={cn(
                "inline-grid h-5 min-w-5 place-items-center rounded-full bg-muted px-1.5 font-mono text-xs text-foreground",
                items.length > 0 && "bg-warning/20 text-warning",
              )}
            >
              {items.length}
            </span>
          </h3>
          {items.length === 0 ? (
            <p className="flex items-center gap-2 text-sm text-muted-foreground">
              <CheckCircle2 className="size-4 text-success" />
              Không có gì cần kiểm tra.
            </p>
          ) : (
            <ul className="flex flex-col gap-1.5" aria-label="Các mục cần kiểm tra">
              {items.map((item) => (
                <li key={item.key}>
                  <button
                    type="button"
                    className="grid w-full grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-2 rounded-lg bg-background p-2 text-left text-sm shadow-sm hover:ring-1 hover:ring-border disabled:opacity-60"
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
          )}
        </section>

        <section className="flex flex-col gap-2 py-3" aria-labelledby="report-review">
          <h3 id="report-review" className="text-[13px] font-semibold text-muted-foreground">
            Lượt soát
          </h3>
          {report.reviewOff ? (
            <PanelNote className="px-0">Lượt soát đã tắt ở lần dịch này.</PanelNote>
          ) : report.reviewed === null || report.changed === null ? (
            <PanelNote className="px-0">Bản dịch này không ghi số đoạn lượt soát đã soát.</PanelNote>
          ) : (
            <div className="grid gap-0.5">
              <b className="font-mono text-2xl font-bold tracking-tight">{report.changed} đoạn</b>
              <span className="text-sm text-muted-foreground">
                đã được sửa trên {report.reviewed} đoạn đã soát
                {report.reviewed > 0 ? ` (${percent.format((report.changed / report.reviewed) * 100)}%)` : ""}
              </span>
              {report.reviewRejected > 0 && (
                <span className="text-sm text-muted-foreground">{report.reviewRejected} đoạn bị chốt chặn từ chối, giữ bản nháp.</span>
              )}
            </div>
          )}
          {onOpenReview && !report.reviewOff && (
            <Button variant="outline" size="sm" className="self-start" onClick={onOpenReview}>
              Xem các chỗ sửa
            </Button>
          )}
        </section>

        <section className="py-3">
          <Collapsible>
            <CollapsibleTrigger className="group flex w-full items-center justify-between text-[13px] font-semibold text-muted-foreground">
              Chi phí và thời gian
              <ChevronDown className="size-3.5 transition-transform group-data-[panel-open]:rotate-180" />
            </CollapsibleTrigger>
            <CollapsibleContent>
              <dl className="mt-3 grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 gap-y-1 text-sm" aria-label="Chi phí và thời gian">
                <dt className="text-muted-foreground">Tổng tiền mọi lần chạy</dt>
                <dd className="text-right font-mono font-medium tabular-nums">
                  {report.totalUsd === null && report.planRuns > 0 && !report.unpricedRuns
                    ? `dùng ${planText(report.model)}`
                    : usdOrUnknown(report.totalUsd)}
                  {report.runs > 1 ? ` · ${report.runs} lần` : ""}
                </dd>
                {report.unpricedRuns > 0 && report.totalUsd !== null && (
                  <dd className="col-span-2 text-xs text-muted-foreground">
                    {report.unpricedRuns} lần chạy không biết giá, chưa cộng vào.
                  </dd>
                )}
                {report.planRuns > 0 && report.totalUsd !== null && (
                  <dd className="col-span-2 text-xs text-muted-foreground">{report.planRuns} lần chạy dùng gói, không tính tiền.</dd>
                )}
                <dt className="col-span-2 mt-1 text-xs font-semibold text-muted-foreground">Lần dịch đầu</dt>
                {report.passes.map((p) => (
                  <Kv key={p.pass} label={`· ${p.label}`} value={p.calls > 0 ? (p.plan ? "theo gói" : usdOrUnknown(p.usd)) : "bỏ qua"} />
                ))}
                {report.model && <Kv label="Model" value={report.model} />}
                <Kv label="Ngày dịch" value={formatDate(translation.date)} />
                {report.elapsed !== null && <Kv label="Thời gian dịch" value={formatDuration(report.elapsed)} />}
                {summary && <dd className="col-span-2 mt-1 text-xs text-muted-foreground">Lần chạy gần nhất: {summary}</dd>}
                {rows.map((row) => (
                  <Kv key={row.label} label={row.label} value={row.value} small />
                ))}
              </dl>
              <p className="mt-2 text-xs text-muted-foreground">
                Số tiền do nhà cung cấp báo, là ước tính; lần chạy nhà cung cấp không báo giá ghi "chưa rõ giá".
              </p>
            </CollapsibleContent>
          </Collapsible>
        </section>
      </PanelBody>
    </>
  );
}

function Kv({ label, value, small }: { label: string; value: string; small?: boolean }) {
  return (
    <>
      <dt className={cn("text-muted-foreground", small && "text-xs")}>{label}</dt>
      <dd className={cn("text-right font-medium tabular-nums", small ? "text-xs" : "font-mono")}>{value}</dd>
    </>
  );
}
