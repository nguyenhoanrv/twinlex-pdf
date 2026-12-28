import { shortModel } from "../../dialogs/translate-model";
import { PASS_LABELS, type PassStats, summarizeRuns } from "../../state/run-stats";
import type { PassName, ProxyStats, TranslateResult } from "../../translate/client";
import type { ReviewEntry, RunRecord } from "../../translate/sidecar";

export interface PassFigures extends PassStats {
  label: string;
  /** Share of the whole (0–1), of the money or of the tokens (`TranslationReport.shareOf`). */
  share: number;
}

export interface RunRow {
  id: string;
  kind: RunRecord["kind"];
  status: RunRecord["status"];
  /** Page string of the run ("1-12"); null when not recorded. */
  pages: string | null;
  date: string;
  seconds: number | null;
  usd: number | null;
  plan: boolean;
}

/** Figures for the Translation tab, over every run of the document (failed, cancelled, rebuild and append runs also cost time and tokens). */
export interface TranslationReport {
  /** Model of the first translation: names the plan that paid. */
  model: string | null;
  /** Short names of every model used, without repeats. */
  models: string[];
  /** Money of the runs with a known price; null when no run has one. */
  totalUsd: number | null;
  unpricedRuns: number;
  /** Runs paid by a plan. */
  planRuns: number;
  /** Running time (seconds); null when unknown. */
  seconds: number | null;
  tokens: number;
  passes: PassFigures[];
  /** What the shares of the passes compare: money when every pass has a price, otherwise tokens. */
  shareOf: "usd" | "tokens";
  /** Newest first. */
  runs: RunRow[];
  /** Time of each measured step, summed over the runs. */
  steps: { label: string; seconds: number }[];
  /** Paragraphs the review pass reviewed and fixed (across runs that still contribute to the translation); null when there are no figures. */
  reviewed: number | null;
  changed: number | null;
  /** Review-pass paragraphs rejected by the guard. */
  reviewRejected: number;
  reviewOff: boolean;
  /** Where the paragraphs of the latest run came from; null when not recorded. */
  sources: Pick<ProxyStats, "override" | "memory" | "llm_items"> | null;
}

const STEPS: [string, string][] = [
  ["ocr_s", "Nhận dạng chữ (OCR)"],
  ["glossary_s", "Rút thuật ngữ"],
  ["translate_s", "Dịch"],
];

const byStart = (a: RunRecord, b: RunRecord) => a.started_at.localeCompare(b.started_at);
export const tokensOf = (p: PassStats): number => p.promptTokens + p.completionTokens;

function secondsOf(r: RunRecord): number | null {
  const s = (Date.parse(r.finished_at) - Date.parse(r.started_at)) / 1000;
  return Number.isFinite(s) && s > 0 ? s : null;
}

/** A log line made from `result.json`, for a translation whose log is missing. */
function recordOf(part: Partial<TranslateResult>, result: TranslateResult, kind: RunRecord["kind"]): RunRecord {
  const finished = part.finished_at ?? result.finished_at;
  const end = Date.parse(finished);
  const started = Number.isNaN(end) ? finished : new Date(end - (part.elapsed_s ?? 0) * 1000).toISOString();
  return {
    pdf: result.input,
    out_dir: result.out_dir,
    run_id: `${kind}-${finished}`,
    kind,
    status: "ok",
    started_at: started,
    finished_at: finished,
    model: part.model ?? result.model ?? null,
    review_model: result.review_model ?? null,
    pages: "",
    page_count: 0,
    chars: 0,
    usage: (part.usage ?? {}) as Record<PassName, NonNullable<TranslateResult["usage"]>[PassName] & object>,
    cost_usd: part.cost_usd ?? null,
    billing: part.billing,
    timing: (part.timing ?? {}) as RunRecord["timing"],
    reviewed_items: 0,
    changed_items: 0,
  };
}

function recordsOf(result: TranslateResult): RunRecord[] {
  const last = recordOf(result, result, result.rebuild ? "rebuild" : "translate");
  return result.first_run ? [recordOf(result.first_run, result, "translate"), last] : [last];
}

/** Merges `result.json` with the document's run log (`runs.jsonl`); without the log, the figures of `result.json` are used. */
export function reportOf(result: TranslateResult, runs: readonly RunRecord[] | null, review: readonly ReviewEntry[]): TranslationReport {
  const logged = (runs ?? []).filter((r) => r.out_dir === result.out_dir).sort(byStart);
  const own = logged.length ? logged : recordsOf(result);
  const { total, passes } = summarizeRuns(own);
  const current = logged.filter((r) => result.run_ids.includes(r.run_id));
  const first = current.find((r) => r.kind !== "rebuild") ?? current[0] ?? own[0];
  const used = current.length ? summarizeRuns(current).total : null;
  const stats = result.proxy_stats;

  const priced = passes.every((p) => p.unpricedRuns === 0 && p.planRuns === 0) && passes.some((p) => p.usd > 0);
  const size = (p: PassStats) => (priced ? p.usd : tokensOf(p));
  // a skipped pass can still carry the token count of the run it was reused from; `summarizeRuns` already leaves it out
  const whole = passes.reduce((n, p) => n + size(p), 0);
  const seconds = own.reduce((n, r) => n + (secondsOf(r) ?? 0), 0);
  return {
    model: first.model,
    models: [...new Set([...own.map((r) => r.model), ...(result.models ?? [])].flatMap((m) => (m ? [shortModel(m)] : [])))],
    totalUsd: total.unpricedRuns + total.planRuns === total.runs ? null : total.usd,
    unpricedRuns: total.unpricedRuns,
    planRuns: total.planRuns,
    seconds: seconds || null,
    tokens: passes.reduce((n, p) => n + tokensOf(p), 0),
    passes: passes.map((p) => ({ ...p, label: PASS_LABELS[p.pass], share: whole > 0 ? size(p) / whole : 0 })),
    shareOf: priced ? "usd" : "tokens",
    runs: own
      .map((r) => ({
        id: r.run_id,
        kind: r.kind,
        status: r.status,
        pages: r.pages || null,
        date: r.finished_at,
        seconds: secondsOf(r),
        usd: r.cost_usd,
        plan: r.cost_usd === null && r.billing === "plan",
      }))
      .reverse(),
    steps: STEPS.flatMap(([key, label]) => {
      const sum = own.reduce((n, r) => n + (r.timing[key] ?? 0), 0);
      return sum > 0 ? [{ label: key === "translate_s" && passes[2].calls > 0 ? "Dịch và soát" : label, seconds: sum }] : [];
    }),
    reviewed: used ? used.reviewedItems : (stats?.reviewed_items ?? null),
    changed: used ? used.changedItems : (stats?.changed_items ?? null),
    reviewRejected: review.filter((r) => r.status === "rejected").length,
    reviewOff: result.review_model === null,
    sources: stats ?? null,
  };
}
