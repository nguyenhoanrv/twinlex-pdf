// Stats screen data built from the run log: filtering by month range, a contiguous month series (months without runs are 0), the hint
// sentence, and time per page by model. Summing cost, pages and review rate lives in `state/run-stats.ts`.

import { type MonthStats, monthOf, type PassStats, type RunStatsSummary, summarizeRuns } from "../state/run-stats";
import type { RecentView } from "../translate/client";
import type { RunRecord, RunStats } from "../translate/sidecar";

/** Time range: the most recent N months (including the current month) or everything. */
export type StatsRange = 3 | 6 | "all";

const money2 = new Intl.NumberFormat("vi-VN", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const money3 = new Intl.NumberFormat("vi-VN", { minimumFractionDigits: 3, maximumFractionDigits: 3 });
const number = new Intl.NumberFormat("vi-VN", { maximumFractionDigits: 1 });

/** Total cost: "1,84 USD". */
export const usd = (v: number): string => `${money2.format(v)} USD`;
/** Total cost without the unit, for bar labels: "1,84". */
export const usdNumber = (v: number): string => money2.format(v);
/** Cost per page: "0,017 USD". */
export const usdPerPage = (v: number): string => `${money3.format(v)} USD`;
export const percent = (x: number): string => `${number.format(x * 100)}%`;
export const formatNumber = (v: number): string => number.format(v);

/** "YYYY-MM" in the machine's local time. */
export const monthKey = (d: Date): string => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;

function shiftMonth(key: string, delta: number): string {
  const [y, m] = key.split("-").map(Number);
  return monthKey(new Date(y, m - 1 + delta, 1));
}

/** "T11"; with the year ("T11/2025") when it differs from the current year. */
export function shortMonth(key: string, currentYear: number): string {
  const [y, m] = key.split("-").map(Number);
  return y === currentYear ? `T${m}` : `T${m}/${y}`;
}

/** Compact month range: "T6–T11/2026", or "T11/2025–T2/2026" across years. */
export function spanLabel(first: string, last: string): string {
  const [y1, m1] = first.split("-").map(Number);
  const [y2, m2] = last.split("-").map(Number);
  return y1 === y2 ? `T${m1}–T${m2}/${y2}` : `T${m1}/${y1}–T${m2}/${y2}`;
}

/** Formats as "Tháng 11/2026". */
export function longMonth(key: string): string {
  const [y, m] = key.split("-").map(Number);
  return `Tháng ${m}/${y}`;
}

export interface MonthRow extends MonthStats {
  /** Number of documents with pages translated in the month. */
  docs: number;
}

export interface RangeView {
  /** Contiguous months from oldest to newest; months without any run are 0. */
  months: MonthRow[];
  summary: RunStatsSummary;
  /** Number of documents with pages translated in the range. */
  docs: number;
  /** When fewer months have data than the selected range: the number of months from the first run until now; null when complete. */
  shortOf: number | null;
  current: string;
}

/** A run that contributes new pages (a successful normal translate or translate-more). */
const addsPages = (r: RunRecord): boolean => r.status === "ok" && r.kind !== "rebuild" && r.page_count > 0;

const docsOf = (runs: readonly RunRecord[]): number => new Set(runs.filter(addsPages).map((r) => r.pdf)).size;

function emptyMonth(month: string): MonthRow {
  return {
    month,
    docs: 0,
    runs: 0,
    failedRuns: 0,
    usd: 0,
    unpricedRuns: 0,
    planRuns: 0,
    pages: 0,
    usdPerPage: null,
    reviewedItems: 0,
    changedItems: 0,
    changedRate: null,
  };
}

/** Filters the log by month range and aggregates it. Runs with an invalid date belong to no month, so they only count under "Tất cả". */
export function rangeView(all: readonly RunRecord[], range: StatsRange, now: Date): RangeView {
  const current = monthKey(now);
  const dated = all.map((r) => [r, monthOf(r)] as const);
  const known = dated.flatMap(([, m]) => (m ? [m] : [])).sort();
  const first = known[0] ?? current;
  const last = known.length && known[known.length - 1] > current ? known[known.length - 1] : current;
  let start = first;
  let shortOf: number | null = null;
  if (range !== "all") {
    const wanted = shiftMonth(current, -(range - 1));
    if (first > wanted) {
      let n = 1;
      for (let k = first; k < current; k = shiftMonth(k, 1)) n++;
      shortOf = n;
    } else start = wanted;
  }
  const runs = range === "all" ? [...all] : dated.filter(([, m]) => m !== undefined && m >= start).map(([r]) => r);
  const summary = summarizeRuns(runs);
  const byMonth = new Map(summary.months.map((m) => [m.month, m]));
  const months: MonthRow[] = [];
  if (all.length) {
    for (let k = start; k <= last; k = shiftMonth(k, 1)) {
      const stats = byMonth.get(k);
      months.push(stats ? { ...stats, docs: docsOf(runs.filter((r) => monthOf(r) === k)) } : emptyMonth(k));
    }
  }
  return { months, summary, docs: docsOf(runs), shortOf, current };
}

/** Hint sentence: this month compared with the average of earlier months in the range. */
export function monthHint(view: RangeView): string {
  const now = view.months.find((m) => m.month === view.current);
  const before = view.months.filter((m) => m.month < view.current);
  if (!before.length)
    return now && now.usd > 0 ? `Mới có số liệu của tháng này (${usd(now.usd)}), chưa có tháng trước để so.` : "Chưa có tháng trước để so.";
  const avg = before.reduce((s, m) => s + m.usd, 0) / before.length;
  const spent = now?.usd ?? 0;
  const span = `trung bình ${usd(avg)} mỗi tháng của ${before.length} tháng trước`;
  if (spent === 0) return `Tháng này chưa tốn gì; ${span}.`;
  if (avg === 0) return `Tháng này ${usd(spent)}, các tháng trước trong khoảng không tốn gì.`;
  const diff = (spent - avg) / avg;
  if (Math.abs(diff) < 0.05) return `Tháng này ${usd(spent)}, gần bằng ${span}.`;
  return `Tháng này ${usd(spent)}, ${diff > 0 ? "cao" : "thấp"} hơn ${percent(Math.abs(diff))} so với ${span}.`;
}

/** Wall-clock duration of the run (seconds); null when a timestamp is invalid. */
function wallSeconds(r: RunRecord): number | null {
  const s = (Date.parse(r.finished_at) - Date.parse(r.started_at)) / 1000;
  return Number.isFinite(s) && s > 0 ? s : null;
}

export interface ModelRow {
  model: string | null;
  docs: number;
  pages: number;
  usdPerPage: number | null;
  secondsPerPage: number | null;
  changedRate: number | null;
  /** Some runs were paid by a plan: without a price per page it is "by plan", not zero. */
  plan: boolean;
}

/** One row per model, in `summarizeRuns` order (most expensive first). */
export function modelRows(all: readonly RunRecord[]): ModelRow[] {
  return summarizeRuns(all).models.map((m) => {
    const own = all.filter((r) => r.model === m.model && addsPages(r));
    const timed = own.flatMap((r) => {
      const s = wallSeconds(r);
      return s === null ? [] : [[s, r.page_count] as const];
    });
    const timedPages = timed.reduce((s, [, p]) => s + p, 0);
    return {
      model: m.model,
      docs: docsOf(own),
      pages: m.pages,
      usdPerPage: m.usdPerPage,
      secondsPerPage: timedPages > 0 ? timed.reduce((s, [t]) => s + t, 0) / timedPages : null,
      changedRate: m.changedRate,
      plan: m.planRuns > 0,
    };
  });
}

export interface DocRow {
  pdf: string;
  usd: number;
  /** Money by pass, in the order glossary, draft, review. */
  passes: PassStats[];
  planRuns: number;
  unpricedRuns: number;
}

/** What each document cost, most expensive first. */
export function docRows(runs: readonly RunRecord[]): DocRow[] {
  const byDoc = new Map<string, RunRecord[]>();
  for (const r of runs) byDoc.set(r.pdf, [...(byDoc.get(r.pdf) ?? []), r]);
  return [...byDoc]
    .map(([pdf, own]) => {
      const { total, passes } = summarizeRuns(own);
      return { pdf, usd: total.usd, passes, planRuns: total.planRuns, unpricedRuns: total.unpricedRuns };
    })
    .sort((a, b) => b.usd - a.usd);
}

/**
 * Number of Library documents with incomplete data: translated, but the translation directory has no run in the log (translated before
 * the log existed, or the log was deleted), plus documents whose log Rust could not read.
 */
export function docsWithoutRuns(stats: RunStats, recents: readonly RecentView[]): number {
  const logged = new Set(stats.runs.map((r) => r.out_dir));
  const dirs = new Set(recents.filter((r) => r.status !== "new" && r.outputs_exist).map((r) => r.out_dir));
  let missing = 0;
  for (const dir of dirs) if (!logged.has(dir)) missing++;
  return missing + stats.skipped;
}
