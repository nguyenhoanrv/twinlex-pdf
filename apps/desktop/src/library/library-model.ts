// Pure part of the Library screen: per-document status derived from library entries (`recents.json`) and the queue, the five filters,
// diacritic-insensitive search, the Continue reading row, and the numbers of the monthly summary tiles (from the run log `runs.jsonl`).
import { count, parseSpec } from "../pdf/page-set";
import { foldText } from "../state/library";
import { isActivePhase, type QueueJob, type QueueState } from "../state/queue";
import { monthOf, type RunSummary, summarizeRuns } from "../state/run-stats";
import { baseName, type RecentView } from "../translate/client";
import { planOf, planText } from "../translate/plans";
import type { RunRecord } from "../translate/sidecar";

export type LibraryFilter = "all" | "reading" | "done" | "new" | "issue";

export const FILTERS: readonly { value: LibraryFilter; label: string }[] = [
  { value: "all", label: "Tất cả" },
  { value: "reading", label: "Đang đọc" },
  { value: "done", label: "Đã dịch" },
  { value: "new", label: "Chưa dịch" },
  { value: "issue", label: "Cần xử lý" },
];

/** Status shown on the document card, in priority order when several apply at once. */
export type DocStatus =
  "missing_pdf" | "running" | "waiting" | "needs_retranslate" | "error" | "missing_outputs" | "new" | "partial" | "done";

/** Tone of the status dot: ok green, busy accent color, danger red, none gray. */
export type StatusTone = "ok" | "busy" | "danger" | "none";

export interface DocView {
  recent: RecentView;
  status: DocStatus;
  /** e.g. "Đã dịch", "Đã dịch trang 1–12", "Đang dịch"… */
  label: string;
  tone: StatusTone;
  /** Displayed name: `title_vi`, then `title`, then the file name. */
  title: string;
}

/** Document name: the Vietnamese title written by the core, else the original title, else the file name. */
export function docTitle(r: Pick<RecentView, "pdf" | "title" | "title_vi">): string {
  return r.title_vi?.trim() || r.title?.trim() || baseName(r.pdf);
}

/** Translation does not cover the whole book: translated page ranges like "1–12, 20–24"; null when it covers all or is unreadable. */
export function partialPages(r: Pick<RecentView, "pages" | "total_pages">): string | null {
  if (!r.pages) return null;
  if (!r.total_pages) return r.pages.replace(/-/g, "–");
  try {
    if (count(parseSpec(r.pages, r.total_pages)) >= r.total_pages) return null;
  } catch {
    // unrecognized page string: still shown verbatim
  }
  return r.pages.replace(/-/g, "–").replace(/,/g, ", ");
}

/** The queued or running job of `pdf` (running first), or the latest failed job when there is none. */
function jobOf(queue: QueueState, pdf: string): QueueJob | null {
  const mine = queue.jobs.filter((j) => j.pdf === pdf);
  return (
    mine.find((j) => isActivePhase(j.phase)) ??
    mine.find((j) => j.phase === "waiting") ??
    mine.filter((j) => j.phase === "error").pop() ??
    null
  );
}

const LABELS: Record<Exclude<DocStatus, "partial">, string> = {
  missing_pdf: "Không thấy file gốc",
  running: "Đang dịch",
  waiting: "Đang chờ dịch",
  needs_retranslate: "Cần dịch lại",
  error: "Lỗi",
  missing_outputs: "Thiếu file kết quả",
  new: "Chưa dịch",
  done: "Đã dịch",
};

const TONES: Record<DocStatus, StatusTone> = {
  missing_pdf: "danger",
  running: "busy",
  waiting: "none",
  needs_retranslate: "danger",
  error: "danger",
  missing_outputs: "danger",
  new: "none",
  partial: "ok",
  done: "ok",
};

export function docStatus(r: RecentView, queue: QueueState): DocStatus {
  if (!r.pdf_exists) return "missing_pdf";
  const job = jobOf(queue, r.pdf);
  if (job && isActivePhase(job.phase)) return "running";
  if (job?.phase === "waiting") return "waiting";
  if (r.status === "needs_retranslate") return "needs_retranslate";
  if (r.status === "error" || (r.status === "new" && job?.phase === "error")) return "error";
  if (r.status === "new") return "new";
  if (!r.outputs_exist) return "missing_outputs";
  return partialPages(r) ? "partial" : "done";
}

export function docView(r: RecentView, queue: QueueState): DocView {
  const status = docStatus(r, queue);
  const label = status === "partial" ? `Đã dịch trang ${partialPages(r)}` : LABELS[status];
  return { recent: r, status, label, tone: TONES[status], title: docTitle(r) };
}

/** In progress: has a current page and has not reached the last page (unknown page count counts as not reached). */
export const isReading = (r: Pick<RecentView, "last_page" | "total_pages">): boolean =>
  r.last_page !== null && (r.total_pages === null || r.last_page < r.total_pages);

const ISSUES: readonly DocStatus[] = ["error", "needs_retranslate", "missing_pdf", "missing_outputs"];

export function matchesFilter(d: DocView, filter: LibraryFilter): boolean {
  switch (filter) {
    case "all":
      return true;
    case "reading":
      return isReading(d.recent);
    case "done":
      return d.status === "done" || d.status === "partial";
    case "new":
      return d.recent.status === "new";
    case "issue":
      return ISSUES.includes(d.status);
  }
}

/** Every search word must appear in the document name (Vietnamese, original, file name) or the author; diacritic- and case-insensitive. */
export function matchesQuery(d: DocView, query: string, author: string | null = null): boolean {
  const words = foldText(query).split(" ").filter(Boolean);
  if (!words.length) return true;
  const hay = foldText([d.recent.title_vi, d.recent.title, baseName(d.recent.pdf), author].filter(Boolean).join(" "));
  return words.every((w) => hay.includes(w));
}

/** Timestamp (ms) of an ISO string; 0 when invalid or missing. */
const time = (iso: string | null): number => {
  const t = iso ? Date.parse(iso) : NaN;
  return Number.isNaN(t) ? 0 : t;
};

/** Most recently opened first. */
export const byOpened = (a: RecentView, b: RecentView): number => time(b.opened_at) - time(a.opened_at);

export const CONTINUE_MAX = 3;

/** Continue reading row: at most three in-progress documents whose source file still exists, most recently read first. */
export function continueReading(recents: readonly RecentView[]): RecentView[] {
  return recents
    .filter((r) => r.pdf_exists && isReading(r))
    .sort((a, b) => time(b.last_read_at) - time(a.last_read_at))
    .slice(0, CONTINUE_MAX);
}

/** "YYYY-MM" of a timestamp in local machine time. */
export const monthKey = (d: Date): string => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;

export interface MonthTiles {
  month: string;
  previousMonth: string;
  current: RunSummary & { docs: number };
  previous: RunSummary;
  /** Number of documents in progress. */
  reading: number;
}

const EMPTY: RunSummary = summarizeRuns([]).total;

/** Numbers for the summary tiles: this month (per `now`) and last month, from the run log. */
export function monthTiles(runs: readonly RunRecord[], recents: readonly RecentView[], now: Date): MonthTiles {
  const month = monthKey(now);
  const previousMonth = monthKey(new Date(now.getFullYear(), now.getMonth() - 1, 1));
  const { months } = summarizeRuns(runs);
  const find = (m: string) => months.find((x) => x.month === m) ?? EMPTY;
  const docs = new Set(runs.filter((r) => monthOf(r) === month && r.status === "ok" && r.kind !== "rebuild").map((r) => r.pdf)).size;
  return {
    month,
    previousMonth,
    current: { ...find(month), docs },
    previous: find(previousMonth),
    reading: recents.filter(isReading).length,
  };
}

/** Compact read time: "14:30 hôm nay", "hôm qua", or a date. */
export function readAt(iso: string | null, now: Date): string {
  const t = time(iso);
  if (!t) return "";
  const d = new Date(t);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(now) - day(d)) / 86_400_000);
  if (diff === 0) return `lúc ${d.toLocaleTimeString("vi-VN", { hour: "2-digit", minute: "2-digit" })} hôm nay`;
  if (diff === 1) return "hôm qua";
  return `ngày ${d.toLocaleDateString("vi-VN", { day: "numeric", month: "numeric", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" })}`;
}

/** "0,27 USD"; below 0.01 it is written more compactly; null means "chưa biết giá" (price unknown). */
export function formatUsd(usd: number | null): string {
  if (usd === null || !Number.isFinite(usd)) return "chưa biết giá";
  const digits = usd !== 0 && Math.abs(usd) < 0.01 ? 4 : 2;
  return `${usd.toLocaleString("vi-VN", { minimumFractionDigits: 2, maximumFractionDigits: digits })} USD`;
}

/** What a job has cost so far, for a line of its card: "đã tốn 0,27 USD", or the plan that pays for it. */
export const jobCost = (job: Pick<QueueJob, "options" | "costUsd">): string =>
  planOf(job.options.model) ? `dùng ${planText(job.options.model)}` : `đã tốn ${formatUsd(job.costUsd)}`;
