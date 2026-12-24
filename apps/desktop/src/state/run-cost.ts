import type { PassName, PassUsage, TranslateResult } from "../translate/client";
import { planText } from "../translate/plans";

const PASS_LABELS: Record<PassName, string> = { glossary: "Thuật ngữ", draft: "Nháp", review: "Soát" };
const PASS_ORDER: PassName[] = ["glossary", "draft", "review"];
const UNKNOWN_PRICE = "chưa rõ giá";

const number = new Intl.NumberFormat("vi-VN");
const money = new Intl.NumberFormat("vi-VN", { minimumFractionDigits: 3, maximumFractionDigits: 3 });

export interface CostRow {
  label: string;
  value: string;
}

/** Money like "0,042 USD"; below 0,001 USD it is "< 0,001 USD". */
export function formatUsd(usd: number): string {
  return usd < 0.0005 ? "< 0,001 USD" : `${money.format(usd)} USD`;
}

/** Duration like "6 phút 12 giây"; under a minute only seconds, from one hour up hours and minutes. */
export function formatDuration(seconds: number): string {
  const total = Math.max(0, Math.round(seconds));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return m > 0 ? `${h} giờ ${m} phút` : `${h} giờ`;
  if (m > 0) return s > 0 ? `${m} phút ${s} giây` : `${m} phút`;
  return `${s} giây`;
}

const passes = (result: TranslateResult): [PassName, PassUsage][] =>
  PASS_ORDER.flatMap((name) => {
    const usage = result.usage?.[name];
    return usage ? [[name, usage] as [PassName, PassUsage]] : [];
  });

/** Cost of the whole translation, or `null` when unknown (not recorded, or some pass has an unknown price). */
const totalCost = (result: TranslateResult): number | null => (typeof result.cost_usd === "number" ? result.cost_usd : null);

const tokens = (result: TranslateResult, key: "prompt_tokens" | "completion_tokens"): number =>
  passes(result).reduce((n, [, u]) => n + u[key], 0);

/** What a finished run cost: "≈ 0,042 USD", "chưa rõ giá", or for a plan its name and the tokens used. */
export function costText(result: TranslateResult): string {
  if (result.billing === "plan")
    return `dùng ${planText(result.model)} · ${number.format(tokens(result, "prompt_tokens") + tokens(result, "completion_tokens"))} token`;
  const cost = totalCost(result);
  return cost === null ? UNKNOWN_PRICE : `≈ ${formatUsd(cost)}`;
}

/**
 * One-line summary for the info bar, e.g. "≈ 0,042 USD · 182.345 token vào / 61.020 ra · 6 phút 12 giây".
 * Empty string when result.json has no `usage`.
 */
export function summarizeCost(result: TranslateResult): string {
  if (passes(result).length === 0) return "";
  const parts = [
    result.billing === "plan" ? `dùng ${planText(result.model)}` : costText(result),
    `${number.format(tokens(result, "prompt_tokens"))} token vào / ${number.format(tokens(result, "completion_tokens"))} ra`,
  ];
  if (typeof result.elapsed_s === "number") parts.push(formatDuration(result.elapsed_s));
  return parts.join(" · ");
}

/**
 * Where paragraphs came from on this run (the core's `proxy_stats`): manual edit, translation memory or LLM call, e.g.
 * "2 sửa tay · 61 bộ nhớ dịch · 0 gọi LLM". Empty string when result.json has no `proxy_stats` (failed run).
 */
export function paragraphSources(result: TranslateResult): string {
  const s = result.proxy_stats;
  if (!s) return "";
  return `${number.format(s.override)} sửa tay · ${number.format(s.memory)} bộ nhớ dịch · ${number.format(s.llm_items)} gọi LLM`;
}

/** One row per pass that made calls, then the timing lines. Skipped passes (glossary reused, no review) get no row. */
export function costRows(result: TranslateResult): CostRow[] {
  const rows: CostRow[] = passes(result)
    .filter(([, u]) => u.calls > 0)
    .map(([name, u]) => ({
      label: PASS_LABELS[name],
      value: [
        `${number.format(u.prompt_tokens)} vào`,
        `${number.format(u.completion_tokens)} ra`,
        `${number.format(u.calls)} lần gọi`,
        u.billing === "plan" ? "theo gói" : typeof u.cost_usd === "number" ? formatUsd(u.cost_usd) : UNKNOWN_PRICE,
      ].join(" · "),
    }));
  const sources = paragraphSources(result);
  if (sources) rows.push({ label: "Nguồn của đoạn", value: sources });
  if (rows.length === 0) return [];
  if (result.models && result.models.length > 1) rows.push({ label: "Model đã dùng", value: result.models.join(", ") });
  const timing = result.timing ?? {};
  const timed: [string, number | null | undefined][] = [
    ["Thời gian OCR", timing.ocr_s],
    ["Thời gian lượt 0", timing.glossary_s],
    ["Thời gian dịch và soát", timing.translate_s],
    ["Tổng thời gian", result.elapsed_s],
  ];
  for (const [label, seconds] of timed) if (typeof seconds === "number") rows.push({ label, value: formatDuration(seconds) });
  return rows;
}
