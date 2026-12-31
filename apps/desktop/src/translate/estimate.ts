// Cost and time estimate for one translation run: the app's single source of estimates. Pure functions: the character count of the pages to translate is
// counted by the caller (pdf.js `getTextContent` on the original), coefficients are learned from the run log `runs.jsonl` of every document in the Library with the same model and the same
// review mode (Rust `list_run_stats`). Character counts in the log come from the core's counter on the text layer of the same pages, so the two units are close
// but not identical; the estimate is an approximation.
import { count, type PageSet } from "../pdf/page-set";
import type { RunTiming } from "./client";
import { planOf } from "./plans";
import type { RunRecord } from "./sidecar";
import { DEFAULT_SOURCE, type SourceLang } from "./source-lang";

/**
 * Coefficients when there is no history: the BERT run (16 pages) after the cost optimization, 0.2734 USD and 5.1 minutes with the default model
 * (measured on 2026-11-20), over 62,710 characters counted by the pdf.js counter on samples/bert/bert.pdf.
 */
export const DEFAULT_CHARS = 62710;
export const DEFAULT_USD = 0.2734;
export const DEFAULT_SECONDS = 5.1 * 60;
export const DEFAULT_USD_PER_CHAR = DEFAULT_USD / DEFAULT_CHARS;
export const DEFAULT_SECONDS_PER_CHAR = DEFAULT_SECONDS / DEFAULT_CHARS;
/** Image pages have no text layer to count: counted as an average BERT text page (3,919 characters). */
export const IMAGE_PAGE_CHARS = Math.round(DEFAULT_CHARS / 16);

/**
 * Coefficients when there is no Japanese history: measured for real with `twinlex translate` (pass 0 auto-extracted, with review pass, default model) on two JXIV papers
 * (2026-11-27): 932 (4 pages, 12,889 characters) 0.0574 USD and 144 s, 936 (7 pages, 21,885 characters) 0.110 USD and
 * 169 s, i.e. 0.0045–0.0050 USD and 0.0077–0.011 seconds per source character (about 0.015 USD/page); not converted to tokens. Japanese is denser
 * than English, so the per-character price is higher.
 */
export const JA_DEFAULTS = { usdPerChar: 0.0048 / 1000, secondsPerChar: 0.009, imagePageChars: 3200 };
const DEFAULTS: Record<SourceLang, { usdPerChar: number; secondsPerChar: number; imagePageChars: number }> = {
  en: { usdPerChar: DEFAULT_USD_PER_CHAR, secondsPerChar: DEFAULT_SECONDS_PER_CHAR, imagePageChars: IMAGE_PAGE_CHARS },
  ja: JA_DEFAULTS,
};
/** Below this many characters a page is treated as an image page. */
export const IMAGE_PAGE_MAX_CHARS = 40;
/** Note shown next to the estimate when there is no history. */
export const ROUGH_NOTE = "ước tính thô, đo từ một bài với model mặc định";

export type EstimateStep = "ocr" | "glossary" | "translate" | "map";
export const ESTIMATE_STEPS: readonly EstimateStep[] = ["ocr", "glossary", "translate", "map"];
const STEP_KEY: Record<EstimateStep, keyof RunTiming> = { ocr: "ocr_s", glossary: "glossary_s", translate: "translate_s", map: "map_s" };

export interface Estimate {
  /** Number of pages to translate. */
  pages: number;
  /** Number of characters to translate (image pages counted as `IMAGE_PAGE_CHARS`). */
  chars: number;
  /** null when there is history but no run has a price (the provider does not report it): shows "chưa biết giá". Always null when a plan pays. */
  usd: number | null;
  /** Name of the plan that pays for the model; missing or null: paid per use. */
  plan?: string | null;
  seconds: number;
  /**
   * Seconds per step, learned from the runs' `timing`; null for a step that has never been measured. OCR only appears when there are image pages (documents
   * with a text layer do not run OCR). The whole group is null when there is no history.
   */
  steps: Record<EstimateStep, number | null> | null;
  /** No run with the same model and review mode yet: uses the default coefficients (`ROUGH_NOTE`). */
  rough: boolean;
  /** Number of image pages among the pages to translate. */
  imagePages: number;
  /** Number of runs used for the coefficients. */
  runs: number;
}

export interface EstimateInput {
  pages: PageSet;
  /** Character count of a page (from 1); null while not counted yet. */
  chars(page: number): number | null;
  /** Run log of every document in the Library. */
  history: readonly RunRecord[];
  /** Model to be used (Settings, then the env file, then the core's default); null means runs of any model can be used for coefficients. */
  model: string | null;
  /** Whether there is a review pass. */
  review: boolean;
  /** Source language of the document (guessed or chosen by the user); English when missing. Only runs in the same language are used for coefficients. */
  sourceLang?: SourceLang;
  /** Pages among `pages` that cost no LLM call (translated again from the translation memory): they count toward time, not price. */
  freePages?: PageSet;
}

/** Total characters to translate, counting image pages as `IMAGE_PAGE_CHARS`; null while some page is not counted yet. */
export function wordsOf(
  pages: PageSet,
  chars: (page: number) => number | null,
  sourceLang: SourceLang = DEFAULT_SOURCE,
): { chars: number; imagePages: number } | null {
  let total = 0;
  let imagePages = 0;
  for (const [a, b] of pages)
    for (let p = a; p <= b; p++) {
      const n = chars(p);
      if (n === null) return null;
      if (n < IMAGE_PAGE_MAX_CHARS) {
        imagePages++;
        total += DEFAULTS[sourceLang].imagePageChars;
      } else total += n;
    }
  return { chars: total, imagePages };
}

/**
 * Runs usable for coefficients: finished normal or append runs (a rebuild takes translations from memory so it is much cheaper; failed or cancelled runs
 * stop midway), with text, the same model, the same review mode (`review_model` null means review is off).
 */
export function learnable(run: RunRecord, model: string | null, review: boolean, sourceLang: SourceLang = DEFAULT_SOURCE): boolean {
  return (
    run.status === "ok" &&
    run.kind !== "rebuild" &&
    run.chars > 0 &&
    (!model || run.model === model) &&
    (run.review_model !== null) === review &&
    (run.source_lang ?? DEFAULT_SOURCE) === sourceLang
  );
}

const sum = (xs: number[]): number => xs.reduce((s, x) => s + x, 0);

/** Seconds a run took, from `started_at` to `finished_at` without its first-use downloads; null when a timestamp is broken. */
export function wallSeconds(run: RunRecord): number | null {
  const s = (Date.parse(run.finished_at) - Date.parse(run.started_at)) / 1000 - (run.download_s ?? 0);
  return Number.isFinite(s) && s > 0 ? s : null;
}

/** Coefficient sum(value) / sum(unit) over the runs that have a value; null when there are none. */
function rate(
  runs: readonly RunRecord[],
  value: (r: RunRecord) => number | null | undefined,
  unit: (r: RunRecord) => number,
): number | null {
  const pairs = runs.flatMap((r) => {
    const v = value(r);
    return typeof v === "number" && Number.isFinite(v) && unit(r) > 0 ? [[v, unit(r)]] : [];
  });
  return pairs.length ? sum(pairs.map(([v]) => v)) / sum(pairs.map(([, u]) => u)) : null;
}

/** The estimate; null while characters are still being counted (the UI shows "đang ước tính…"). */
export function estimate(input: EstimateInput): Estimate | null {
  const words = wordsOf(input.pages, input.chars, input.sourceLang);
  if (!words) return null;
  const all = estimateWords(count(input.pages), words, input);
  const free = input.freePages?.length ? wordsOf(input.freePages, input.chars, input.sourceLang) : null;
  if (!free || all.usd === null || !words.chars) return all;
  return { ...all, usd: (all.usd * Math.max(0, words.chars - free.chars)) / words.chars };
}

/**
 * Estimate for a precounted number of characters (e.g. the paragraphs that will call the LLM again on rebuild), with the same coefficients as `estimate`. `pages` is the number of pages
 * holding those characters, for display only.
 */
export function estimateWords(
  pages: number,
  words: { chars: number; imagePages: number },
  input: Pick<EstimateInput, "history" | "model" | "review" | "sourceLang">,
): Estimate {
  const lang = input.sourceLang ?? DEFAULT_SOURCE;
  const plan = planOf(input.model)?.name ?? null;
  const runs = input.history.filter((r) => learnable(r, input.model, input.review, lang));
  const wallRate = rate(runs, wallSeconds, (r) => r.chars);
  if (!runs.length || wallRate === null) {
    return {
      pages,
      chars: words.chars,
      usd: plan ? null : words.chars * DEFAULTS[lang].usdPerChar,
      plan,
      seconds: words.chars * DEFAULTS[lang].secondsPerChar,
      steps: null,
      rough: true,
      imagePages: words.imagePages,
      runs: 0,
    };
  }
  const usdRate = rate(
    runs,
    (r) => r.cost_usd,
    (r) => r.chars,
  );
  const steps = Object.fromEntries(
    ESTIMATE_STEPS.map((step) => {
      const key = STEP_KEY[step];
      if (step === "ocr") {
        // OCR scales with the number of image pages, not with the character count
        const perPage = rate(
          runs,
          (r) => r.timing[key],
          (r) => r.page_count,
        );
        return [step, words.imagePages && perPage !== null ? perPage * words.imagePages : null];
      }
      const perChar = rate(
        runs,
        (r) => r.timing[key],
        (r) => r.chars,
      );
      return [step, perChar === null ? null : perChar * words.chars];
    }),
  ) as Record<EstimateStep, number | null>;
  return {
    pages,
    chars: words.chars,
    usd: plan || usdRate === null ? null : usdRate * words.chars,
    plan,
    seconds: wallRate * words.chars,
    steps,
    rough: false,
    imagePages: words.imagePages,
    runs: runs.length,
  };
}

/** "34 trang · khoảng 0,45 USD · khoảng 6 phút" (or "chưa biết giá", "dùng gói Claude"), plus a note when the estimate is rough or there are image pages. */
export function formatEstimate(e: Pick<Estimate, "pages" | "usd" | "plan" | "seconds" | "rough" | "imagePages">): string {
  const price = e.plan
    ? `dùng gói ${e.plan}`
    : e.usd === null
      ? "chưa biết giá"
      : `khoảng ${e.usd < 0.01 ? "dưới 0,01" : e.usd.toLocaleString("vi-VN", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} USD`;
  const minutes = e.seconds < 90 ? "dưới 2 phút" : `khoảng ${Math.round(e.seconds / 60)} phút`;
  const notes = [e.rough ? ROUGH_NOTE : null, e.imagePages ? "có trang ảnh, tính thô" : null].filter(Boolean);
  return `${e.pages} trang · ${price} · ${minutes}${notes.length ? ` (${notes.join("; ")})` : ""}`;
}
