// The same matching rules as `packages/desktop-core/src/library_search.rs`; both run the cases of `fold-cases.json`. A query typed without any
// diacritic matches text with or without them; a query with diacritics matches them exactly.

interface Folded {
  chars: string[];
  /** For each folded char, the range of the input it came from. */
  from: [number, number][];
}

function fold(text: string, strip: boolean): Folded {
  const chars: string[] = [];
  const from: [number, number][] = [];
  // one user-visible letter: the base char and the combining marks after it
  for (const m of text.matchAll(/\P{M}\p{M}*|\p{M}+/gu)) {
    const range: [number, number] = [m.index, m.index + m[0].length];
    if (/^\s/u.test(m[0])) {
      if (chars[chars.length - 1] !== " ") {
        chars.push(" ");
        from.push(range);
      }
      continue;
    }
    const folded = strip
      ? m[0]
          .normalize("NFD")
          // Latin marks only: the voicing marks of Japanese kana make a different letter
          .replace(/[\u0300-\u036f]+/g, "")
          .normalize("NFC")
          .toLowerCase()
          .replace(/đ/g, "d")
      : m[0].normalize("NFC").toLowerCase();
    for (const c of folded) {
      chars.push(c);
      from.push(range);
    }
  }
  return { chars, from };
}

/** Start and end of the first match of `query` in `text`; null when there is none or the query is blank. */
export function findMatch(text: string, query: string): [number, number] | null {
  const raw = query.trim();
  // Japanese voicing marks are combining marks too, so "has diacritics" only looks at the Latin ones
  const accented = /[\u0300-\u036f]/.test(raw.normalize("NFD")) || /[đĐ]/.test(raw);
  const needle = fold(raw, !accented).chars;
  if (!needle.length) return null;
  const hay = fold(text, !accented);
  for (let at = 0; at + needle.length <= hay.chars.length; at++) {
    if (needle.every((c, i) => hay.chars[at + i] === c)) return [hay.from[at][0], hay.from[at + needle.length - 1][1]];
  }
  return null;
}

/** True when `query` is blank or found in `text`. */
export const matches = (text: string, query: string): boolean => !query.trim() || findMatch(text, query) !== null;
