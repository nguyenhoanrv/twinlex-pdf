// Find a piece of text on a page and compute its rectangles, from PDF.js text content (the page need not be rendered).
// Used when creating a highlight (to compute `offset`) and when re-anchoring highlights after the translation changes. Pure logic, tested.
//
// The text-layer text and the paragraph-map text do not match character for character: the text layer breaks lines, sometimes mid-word
// (a known flaw of BabelDOC translations), has ligatures (ﬁ), and Vietnamese diacritics may be in combining form. So every match goes
// through `looseKey`: NFC normalization, ligature splitting (NFKC per character) and removal of all whitespace, keeping a position table back to the original string.

import type { Box } from "../translate/sidecar";
import { containsPoint, type Rotation, rotateBox } from "./parmap";

/** A text item of the page: its text (already NFC) and box in the display frame, normalized 0..1. */
export interface Span {
  text: string;
  box: Box;
}

export interface LooseKey {
  key: string;
  /** `map[i]` is the position in the original string (after NFC) of the i-th character of `key`. */
  map: number[];
}

/** Match key of an already-NFC string; returned positions refer to `s` (already NFC). */
export function looseKey(s: string): LooseKey {
  let key = "";
  const map: number[] = [];
  let i = 0;
  for (const ch of s) {
    if (!/\s/u.test(ch)) {
      for (const k of ch.normalize("NFKC")) {
        if (/\s/u.test(k)) continue;
        key += k;
        for (let j = 0; j < k.length; j++) map.push(i);
      }
    }
    i += ch.length;
  }
  return { key, map };
}

/** Collapse whitespace and normalize to NFC: the stored form of a highlight's `text`. */
export const cleanText = (s: string): string => s.normalize("NFC").replace(/\s+/gu, " ").trim();

/** Every occurrence of `needle` in `hay` (ignoring whitespace), as [start, end) on the NFC form of `hay`. */
export function findAll(hay: string, needle: string): [number, number][] {
  const nfc = hay.normalize("NFC");
  const h = looseKey(nfc);
  const n = looseKey(needle.normalize("NFC")).key;
  if (!n) return [];
  const out: [number, number][] = [];
  let from = 0;
  for (;;) {
    const at = h.key.indexOf(n, from);
    if (at < 0) return out;
    const end = h.map[at + n.length - 1];
    // end is the last matched character; add its length (a UTF-16 surrogate pair has length 2)
    const last = nfc.codePointAt(end) ?? 0;
    out.push([h.map[at], end + (last > 0xffff ? 2 : 1)]);
    from = at + 1;
  }
}

/** The occurrence nearest to `near` (by start position); on a tie take the earlier one. Null if there is none. */
export function findNearest(hay: string, needle: string, near: number): [number, number] | null {
  let best: [number, number] | null = null;
  for (const m of findAll(hay, needle)) if (!best || Math.abs(m[0] - near) < Math.abs(best[0] - near)) best = m;
  return best;
}

/** The size and point transform of PDF.js `PageViewport` that we need (so it can be tested with a fake). */
export interface ViewportLike {
  width: number;
  height: number;
  convertToViewportPoint(x: number, y: number): number[];
}

/** A PDF.js `getTextContent()` text item (excluding `TextMarkedContent`, which has no `str`). */
export interface TextItemLike {
  str: string;
  transform: number[];
  width: number;
  height: number;
}

/**
 * Convert PDF.js text content into spans in the display frame, normalized to the viewport size (any scale).
 * Box of each item: along the text direction (a, b) of length `width`, along the up direction (c, d) from -0.2 to 0.8 of the height
 * (roughly the descender and ascender parts); the viewport handles page rotation.
 */
export function spansFromTextContent(items: readonly unknown[], viewport: ViewportLike): Span[] {
  const spans: Span[] = [];
  for (const raw of items) {
    const it = raw as Partial<TextItemLike>;
    if (typeof it.str !== "string" || !it.str || !Array.isArray(it.transform) || it.transform.length < 6) continue;
    const [a, b, c, d, e, f] = it.transform;
    const width = Number(it.width) || 0;
    const size = Math.hypot(c, d) || Math.hypot(a, b) || Number(it.height) || 0;
    const height = Number(it.height) || size;
    if (width <= 0 || height <= 0) continue;
    const dl = Math.hypot(a, b) || 1;
    const ul = Math.hypot(c, d) || 1;
    const dir = [a / dl, b / dl];
    const up = [c / ul, d / ul];
    const xs: number[] = [];
    const ys: number[] = [];
    for (const t of [0, width]) {
      for (const s of [-0.2 * height, 0.8 * height]) {
        const [px, py] = viewport.convertToViewportPoint(e + dir[0] * t + up[0] * s, f + dir[1] * t + up[1] * s);
        xs.push(px / viewport.width);
        ys.push(py / viewport.height);
      }
    }
    spans.push({ text: it.str.normalize("NFC"), box: [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)] });
  }
  return spans;
}

/** Spans whose center lies inside one of the boxes (display frame), keeping the page's reading order. */
export function spansIn(spans: Span[], boxes: Box[], pad = 0.004): Span[] {
  return spans.filter((s) => {
    const cx = (s.box[0] + s.box[2]) / 2;
    const cy = (s.box[1] + s.box[3]) / 2;
    return boxes.some((b) => containsPoint(b, cx, cy, pad));
  });
}

/**
 * Rectangles of the occurrences of `text` in the concatenation of the spans (ignoring whitespace). Each span's share is split
 * in proportion to its character count over the span width (characters within one span are nearly uniform). Along the horizontal
 * direction of the displayed page; for upright spans (rotated page) the split is vertical. `widthOf` (any unit) replaces the character
 * count when the characters' real widths matter.
 */
export function occurrenceRects(spans: Span[], text: string, widthOf: (s: string) => number = (s) => s.length): Box[][] {
  const joined = spans.map((s) => s.text).join("");
  const starts: number[] = [];
  let acc = 0;
  for (const s of spans) {
    starts.push(acc);
    acc += s.text.length;
  }
  return findAll(joined, text).map(([from, to]) => {
    const rects: Box[] = [];
    spans.forEach((s, i) => {
      const a = Math.max(from, starts[i]);
      const b = Math.min(to, starts[i] + s.text.length);
      if (b <= a) return;
      const n = s.text.length;
      const [x0, y0, x1, y1] = s.box;
      const full = widthOf(s.text) || 1;
      const t0 = widthOf(s.text.slice(0, a - starts[i])) / full;
      const t1 = widthOf(s.text.slice(0, b - starts[i])) / full;
      const vertical = y1 - y0 > (x1 - x0) * 1.5 && n > 1;
      rects.push(vertical ? [x0, y0 + (y1 - y0) * t0, x1, y0 + (y1 - y0) * t1] : [x0 + (x1 - x0) * t0, y0, x0 + (x1 - x0) * t1, y1]);
    });
    return rects;
  });
}

/** Index (into `candidates`) of the occurrence overlapping the selection rectangles the most; 0 when none overlaps. */
export function bestOccurrence(candidates: Box[][], selection: Box[]): number {
  let best = 0;
  let bestScore = 0;
  candidates.forEach((rects, i) => {
    let score = 0;
    for (const r of rects) {
      for (const s of selection) {
        score += Math.max(0, Math.min(r[2], s[2]) - Math.max(r[0], s[0])) * Math.max(0, Math.min(r[3], s[3]) - Math.max(r[1], s[1]));
      }
    }
    if (score > bestScore) {
      best = i;
      bestScore = score;
    }
  });
  return best;
}

/** Text layout of a page on one side: the spans and the display rotation. */
export interface PageText {
  spans: Span[];
  rotation: Rotation;
}

/**
 * Position of `text` within the paragraph's text: the occurrence matching the one the selection overlaps in the text layer.
 * Text that occurs only once is that occurrence; not found gives -1.
 */
export function locateOffset(paraText: string, text: string, selection: Box[], page: PageText | null, paraBoxes: Box[]): number {
  const inPara = findAll(paraText, text);
  if (!inPara.length) return -1;
  if (inPara.length === 1 || !page) return inPara[0][0];
  const shown = paraBoxes.map((b) => rotateBox(b, page.rotation));
  const k = bestOccurrence(occurrenceRects(spansIn(page.spans, shown), text), selection);
  return inPara[Math.min(k, inPara.length - 1)][0];
}
