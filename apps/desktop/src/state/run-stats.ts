// Aggregate the run log (`runs.jsonl` of every document in the Library, Rust `list_run_stats`) for the Statistics screen: by month, by pass, by
// model. Each run is its own line, so a rebuild or append does not lose the previous run's cost; failed and cancelled runs also cost
// money, so they are added to the amount spent.
import type { PassName } from "../translate/client";
import type { RunRecord } from "../translate/sidecar";

export interface RunSummary {
  /** Number of runs. */
  runs: number;
  /** Failed or cancelled runs. */
  failedRuns: number;
  /** Money spent (USD) by runs with a known price, including failed and cancelled ones. */
  usd: number;
  /** Runs with an unknown price (cannot be added to `usd`). */
  unpricedRuns: number;
  /** Runs paid by a plan: they have no price, so they count neither in `usd` nor as unknown. */
  planRuns: number;
  /** Pages translated: successful normal or append translations (a rebuild translates no new pages). */
  pages: number;
  /** `usd` divided by the pages of the runs that are paid per use; null when there are none yet. */
  usdPerPage: number | null;
  reviewedItems: number;
  changedItems: number;
  /** Share of paragraphs the review pass had to change: `changedItems / reviewedItems`; null when no paragraph was reviewed yet. */
  changedRate: number | null;
}

export interface MonthStats extends RunSummary {
  /** "YYYY-MM" in local time when the run started (the core writes `started_at` with its time zone). */
  month: string;
}

export interface ModelStats extends RunSummary {
  /** null when the core could not record the model. */
  model: string | null;
}

export interface PassStats {
  pass: PassName;
  usd: number;
  /** Runs that had this pass but an unknown price. */
  unpricedRuns: number;
  /** Runs whose pass was paid by a plan. */
  planRuns: number;
  promptTokens: number;
  completionTokens: number;
  calls: number;
}

export interface RunStatsSummary {
  total: RunSummary;
  /** Oldest month first. */
  months: MonthStats[];
  /** In the order glossary, draft, review. */
  passes: PassStats[];
  /** Most expensive model first. */
  models: ModelStats[];
}

export const PASS_LABELS: Record<PassName, string> = { glossary: "Rút thuật ngữ", draft: "Dịch nháp", review: "Soát" };
/** One color per pass, the same wherever passes are drawn. */
export const PASS_COLORS: Record<PassName, string> = { glossary: "var(--chart-4)", draft: "var(--chart-2)", review: "var(--chart-1)" };

const PASSES: PassName[] = ["glossary", "draft", "review"];

/** Paid by a plan, at least in part, so without a price. */
const isPlan = (x: { billing?: string; cost_usd?: number | null }): boolean => x.billing === "plan" && !isPrice(x.cost_usd);

const isPrice = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function summarize(runs: readonly RunRecord[]): RunSummary {
  let usd = 0;
  let unpricedRuns = 0;
  let planRuns = 0;
  let paidPages = 0;
  let pages = 0;
  let failedRuns = 0;
  let reviewedItems = 0;
  let changedItems = 0;
  for (const r of runs) {
    if (isPrice(r.cost_usd)) usd += r.cost_usd;
    else if (isPlan(r)) planRuns++;
    else unpricedRuns++;
    if (r.status !== "ok") failedRuns++;
    else if (r.kind !== "rebuild") {
      pages += r.page_count;
      if (!isPlan(r)) paidPages += r.page_count;
    }
    reviewedItems += r.reviewed_items;
    changedItems += r.changed_items;
  }
  return {
    runs: runs.length,
    failedRuns,
    usd,
    unpricedRuns,
    planRuns,
    pages,
    usdPerPage: paidPages > 0 ? usd / paidPages : null,
    reviewedItems,
    changedItems,
    changedRate: reviewedItems > 0 ? changedItems / reviewedItems : null,
  };
}

function groupBy<K>(runs: readonly RunRecord[], key: (r: RunRecord) => K | undefined): Map<K, RunRecord[]> {
  const groups = new Map<K, RunRecord[]>();
  for (const r of runs) {
    const k = key(r);
    if (k === undefined) continue;
    const list = groups.get(k);
    if (list) list.push(r);
    else groups.set(k, [r]);
  }
  return groups;
}

/** Month of a run from the ISO string the core wrote itself (local time of the machine that ran it); a broken string goes into no month. */
export const monthOf = (r: RunRecord): string | undefined => (/^\d{4}-\d{2}-/.test(r.started_at) ? r.started_at.slice(0, 7) : undefined);

export function summarizeRuns(runs: readonly RunRecord[]): RunStatsSummary {
  const months = [...groupBy(runs, monthOf)]
    .map(([month, list]) => ({ month, ...summarize(list) }))
    .sort((a, b) => a.month.localeCompare(b.month));
  const models = [...groupBy(runs, (r) => r.model)].map(([model, list]) => ({ model, ...summarize(list) })).sort((a, b) => b.usd - a.usd);
  const passes = PASSES.map((pass): PassStats => {
    const used = runs.map((r) => r.usage[pass]).filter((u) => u && u.calls > 0);
    return {
      pass,
      usd: used.reduce((s, u) => s + (isPrice(u.cost_usd) ? u.cost_usd : 0), 0),
      unpricedRuns: used.filter((u) => !isPrice(u.cost_usd) && !isPlan(u)).length,
      planRuns: used.filter(isPlan).length,
      promptTokens: used.reduce((s, u) => s + u.prompt_tokens, 0),
      completionTokens: used.reduce((s, u) => s + u.completion_tokens, 0),
      calls: used.reduce((s, u) => s + u.calls, 0),
    };
  });
  return { total: summarize(runs), months, passes, models };
}
