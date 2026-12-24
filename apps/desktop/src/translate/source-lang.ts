// Source language of a document (en, ja) in the app: same rules as the core's `packages/core/src/twinlex/source_lang.py`, both run the cases in
// `fixtures/source-lang-cases.json`. The app only GUESSES from the text pdf.js has read, to show in the Translate dialog; the core detects again when it runs and
// the core's result (`result.source_lang`) is final.

export type SourceLang = "en" | "ja";
/** The user's choice: auto-detect or pick by hand. */
export type SourceChoice = "auto" | SourceLang;

export const SOURCE_CHOICES: readonly SourceChoice[] = ["auto", "en", "ja"];
export const SOURCE_NAMES: Record<SourceLang, string> = { en: "Tiếng Anh", ja: "Tiếng Nhật" };
/** Short label for the original-language field. */
export const SOURCE_LABELS: Record<SourceLang, string> = { en: "EN", ja: "JA" };
export const DEFAULT_SOURCE: SourceLang = "en";

export const MIN_LETTERS = 200;
export const SAMPLE_PAGES = 10;
export const MIN_CHARS_PER_PAGE = 50;
const KANA_SHARE = 0.05;
const CJK_SHARE = 0.2;

/** Letter counts per script: kana (including ー), kanji, Latin. */
export interface ScriptCounts {
  kana: number;
  kanji: number;
  latin: number;
}

export const NO_COUNTS: ScriptCounts = { kana: 0, kanji: 0, latin: 0 };

export interface Detection {
  /** null: fewer than 200 letters yet, or many Han characters without kana (Chinese or another language). */
  lang: SourceLang | null;
  letters: number;
  ambiguousCjk: boolean;
}

const KANA_RE = /[\p{Script=Hiragana}\p{Script=Katakana}ー]/gu;
const HAN_RE = /\p{Script=Han}/gu;
const LATIN_RE = /\p{Script=Latin}/gu;
const count = (text: string, re: RegExp): number => text.match(re)?.length ?? 0;

/** No letters to guess from yet. */
export const NO_DETECTION: Detection = { lang: null, letters: 0, ambiguousCjk: false };

export const isSourceChoice = (value: unknown): value is SourceChoice => value === "auto" || value === "en" || value === "ja";

export function scriptCounts(text: string): ScriptCounts {
  return { kana: count(text, KANA_RE), kanji: count(text, HAN_RE), latin: count(text, LATIN_RE) };
}

export const addCounts = (a: ScriptCounts, b: ScriptCounts): ScriptCounts => ({
  kana: a.kana + b.kana,
  kanji: a.kanji + b.kanji,
  latin: a.latin + b.latin,
});

export const lettersOf = (c: ScriptCounts): number => c.kana + c.kanji + c.latin;

/** `ja` when kana ≥ 5% and kana + kanji ≥ 20% of letters; `en` otherwise when Han characters are few; under 200 letters it is unknown. */
export function detectCounts(c: ScriptCounts): Detection {
  const letters = lettersOf(c);
  if (letters < MIN_LETTERS) return { lang: null, letters, ambiguousCjk: false };
  if (c.kana >= KANA_SHARE * letters && c.kana + c.kanji >= CJK_SHARE * letters) return { lang: "ja", letters, ambiguousCjk: false };
  if (c.kana + c.kanji >= CJK_SHARE * letters) return { lang: null, letters, ambiguousCjk: true };
  return { lang: "en", letters, ambiguousCjk: false };
}

export const detect = (text: string): SourceLang | null => detectCounts(scriptCounts(text)).lang;

/**
 * Guesses from the per-page letter counts in page order: takes pages with text (≥ 50 characters) until there are 200 letters or 10 pages, like the core.
 * `pages` are the pages counted so far; uncounted pages are skipped.
 */
export function detectPages(pages: readonly { chars: number; script: ScriptCounts }[]): Detection {
  let sum = NO_COUNTS;
  let used = 0;
  for (const page of pages) {
    if (page.chars < MIN_CHARS_PER_PAGE) continue;
    sum = addCounts(sum, page.script);
    used++;
    if (lettersOf(sum) >= MIN_LETTERS || used >= SAMPLE_PAGES) break;
  }
  return detectCounts(sum);
}

/** Source language of a translation per `result.json`; a missing key (old output) means English. */
export const sourceLangOf = (result: { source_lang?: unknown } | null | undefined): SourceLang =>
  result?.source_lang === "ja" ? "ja" : DEFAULT_SOURCE;
