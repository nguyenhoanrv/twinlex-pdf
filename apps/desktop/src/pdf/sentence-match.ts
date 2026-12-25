// The part of a paragraph on one side that matches a stretch of its text on the other side. The paragraph map has no sentence alignment, so
// sentences are paired by position, and only when both sides have the same number of them. Pure logic, no DOM.

/** Offsets [start, end) in a paragraph's text (NFC). */
export type TextRange = readonly [start: number, end: number];

/** A full stop after one of these does not end a sentence ("Fig. 3", "et al. [5]"). ICU already keeps going before a lower-case letter. */
const ABBREVIATION =
  /(?:^|[\s([])(?:Fig|Figs|Eq|Eqs|Sec|Ch|No|Nos|Vol|pp?|Tab|Ref|Refs|Dr|Mr|Mrs|Ms|Prof|St|vs|cf|al|e\.g|i\.e|TS|ThS|PGS|GS|Tr)\.\s*$/u;

const WORD = /[\p{L}\p{N}]/u;

let segmenter: Intl.Segmenter | undefined;

/** Sentences of `text`, in order; whitespace around a sentence is left out, and pieces without a letter or digit join the one before. */
export function sentencesOf(text: string): TextRange[] {
  segmenter ??= new Intl.Segmenter("en", { granularity: "sentence" });
  const out: [number, number][] = [];
  let open = false; // the last piece ended in an abbreviation: the next one continues it
  for (const { segment, index } of segmenter.segment(text)) {
    const body = segment.trim();
    if (!body) continue;
    const start = index + segment.indexOf(body);
    const end = start + body.length;
    const last = out[out.length - 1];
    if (last && (open || !WORD.test(body))) last[1] = end;
    else out.push([start, end]);
    open = ABBREVIATION.test(segment);
  }
  return out;
}

/**
 * The sentences of `other` that match the sentences of `own` touched by `range`. Null means the whole paragraph: every sentence is touched,
 * or the two sides do not have the same number of sentences, so pairing them would be a guess.
 */
export function matchingRange(own: string, other: string, range: TextRange): TextRange | null {
  const mine = sentencesOf(own);
  if (mine.length < 2) return null;
  // a stray full stop or space at the edge of a selection does not count as touching that sentence
  const touched = mine.flatMap(([s, e], i) => (WORD.test(own.slice(Math.max(s, range[0]), Math.min(e, range[1]))) ? [i] : []));
  if (!touched.length || touched.length === mine.length) return null;
  const theirs = sentencesOf(other);
  if (theirs.length !== mine.length) return null;
  return [theirs[touched[0]!]![0], theirs[touched[touched.length - 1]!]![1]];
}
