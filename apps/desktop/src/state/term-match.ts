// The single rule for "does this text contain this glossary term": the same as the core's `term_match.py`, which explains it. Both run the cases of
// packages/contracts/fixtures/term-match-cases.json; a change here needs the same change there.
//
// An occurrence is a "word" when the term is a word of the text, on its own or with an ending ("planning" for "plan"), and "inside" when a long term
// sits in a word that starts before it ("redesign" for "design", but also "factor" for "actor"). The core translates both again after a term changes;
// a list shown to the reader takes only "word".

export type Occurrence = "word" | "inside";

const LONG = 4;
const LONG_ABBREVIATION = 6;

// the same characters as the core's `cjk.CLASS`: Han, kana, "・", "ー", CJK punctuation and the full-width forms
const CJK = String.raw`[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}・ー\u3000-\u303F\uFF00-\uFFEF]`;
const CJK_SPACES_RE = new RegExp(String.raw`(?<=${CJK})[ \t\u00A0\u3000]+(?=${CJK})`, "gu");
const STYLE_TAG_RE = /<\/?style[^>]*>/gu;
const PLACEHOLDER_RE = /\{v?\p{Nd}+\}/gu;
const LETTER_RE = /^\p{Script=Latin}/u;
const LETTERS_RE = /^\p{Script=Latin}*/u;
const DIGIT_RE = /^\p{Nd}/u;
const LOWER_RE = /^\p{Ll}/u;
const UPPER_RE = /^\p{Lu}/u;
const ABBREVIATION_RE = /\p{Script=Latin}\p{Lu}/u;

/** The core's `strip_cjk_spaces`: drop the spaces a line break leaves between two Japanese characters. */
const stripCjkSpaces = (s: string): string => s.replace(CJK_SPACES_RE, "");

/** The text to look for terms in: without style tags, formula placeholders and the spaces a line break leaves between two Japanese characters. */
export const searchable = (raw: string): string => stripCjkSpaces(raw.replace(STYLE_TAG_RE, "").replace(PLACEHOLDER_RE, " "));

const words = (s: string): string[] => s.split(/\s+/u).filter(Boolean);
const lastChar = (s: string): string => /.$/su.exec(s)?.[0] ?? "";
const escapeRegExp = (s: string): string => s.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");

interface Term {
  text: string;
  abbreviation: boolean;
  long: boolean;
  pattern: RegExp;
  endings: RegExp | null;
}

function parse(source: string): Term {
  const parts = words(stripCjkSpaces(source));
  const text = parts.join(" ");
  const letters = text.match(/\p{Script=Latin}/gu)?.length ?? 0;
  const abbreviation = ABBREVIATION_RE.test(text);
  const last = lastChar(text);
  const endings = /e/i.test(last) ? "s|d" : `e?s|${last}?(?:ed|ing)`;
  return {
    text,
    abbreviation,
    long: letters >= (abbreviation ? LONG_ABBREVIATION : LONG),
    pattern: new RegExp(parts.map(escapeRegExp).join("\\s+"), "giu"),
    endings: letters >= LONG - 1 && LETTER_RE.test(last) ? new RegExp(`^(?:${endings})$`, "iu") : null,
  };
}

const parsed = new Map<string, Term>();
function termOf(source: string): Term {
  let term = parsed.get(source);
  if (!term) parsed.set(source, (term = parse(source)));
  return term;
}

function startsWord(hit: string, before: string): boolean {
  // a capital after a small letter starts a word too: "EncoderandDecoder", "BiLSTM"
  if (LETTER_RE.test(hit)) return !LETTER_RE.test(before) || (LOWER_RE.test(before) && UPPER_RE.test(hit));
  return !(DIGIT_RE.test(hit) && DIGIT_RE.test(before));
}

function endsWord(term: Term, hit: string, after: string): boolean {
  const last = lastChar(hit);
  if (DIGIT_RE.test(last)) return !DIGIT_RE.test(after);
  const rest = LETTER_RE.test(last) ? (LETTERS_RE.exec(after)?.[0] ?? "") : "";
  return (
    !rest ||
    term.long ||
    (LOWER_RE.test(last) && UPPER_RE.test(rest)) ||
    (term.abbreviation && words(hit).join(" ") === term.text) || // "SMEs", "BERTBASE", but not "after" for "AF"
    (term.endings?.test(rest) ?? false)
  );
}

/** How the term `source` occurs in `text` (from `searchable`), null when it does not. */
export function occurrence(source: string, text: string): Occurrence | null {
  const term = termOf(source);
  if (!term.text) return null;
  let inside = false;
  for (const m of text.matchAll(term.pattern)) {
    const hit = m[0];
    if (!endsWord(term, hit, text.slice(m.index + hit.length))) continue;
    if (startsWord(hit, lastChar(text.slice(Math.max(0, m.index - 2), m.index)))) return "word";
    inside ||= term.long && LETTER_RE.test(hit);
  }
  return inside ? "inside" : null;
}

/** Whether the raw source text `raw` contains one of the terms `sources`, at either level: the paragraphs the core translates again. */
export function contains(raw: string, sources: readonly string[]): boolean {
  const text = searchable(raw);
  return sources.some((s) => occurrence(s, text) !== null);
}
