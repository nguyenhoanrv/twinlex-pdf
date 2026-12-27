// Highlights and notes of a translation (`<out>/notes.json`): load, add, edit, delete, write sequentially, and rebind highlights
// after the translation changes (retranslated, or rebuilt after a paragraph edit).
import { z } from "zod";
import { mergeRects, type ParagraphMap, paragraphText, rotateBox } from "../pdf/parmap";
import { cleanText, findAll, findNearest, locateOffset, occurrenceRects, type PageText, spansIn } from "../pdf/text-locate";
import type { Side } from "../translate/assist";
import {
  type Box,
  emptySidecar,
  HIGHLIGHT_COLORS,
  type Highlight,
  type HighlightColor,
  loadNotes,
  type NotesFile,
  type ParagraphRecord,
  saveNotes,
} from "../translate/sidecar";
import { type ListSnapshot, SidecarList } from "./sidecar-list";

export interface NotesIO {
  load(outDir: string): Promise<NotesFile>;
  save(outDir: string, notes: NotesFile): Promise<void>;
}

const defaultIO: NotesIO = { load: loadNotes, save: saveNotes };

export type NotesSnapshot = ListSnapshot<Highlight>;

/** Maximum number of highlights kept per document; beyond this, adding is refused (so the file and UI stay light). */
export const MAX_HIGHLIGHTS = 5000;
/** Maximum number of rectangles of one highlight (the core's `annotate.py` also cuts at 500). */
export const MAX_RECTS = 500;
/** Longest note kept (characters). */
export const MAX_NOTE = 20000;
/** Longest selected text kept in a highlight (characters); the rest is cut, and the offset stays correct for the first part. */
export const MAX_TEXT = 4000;

let seq = 0;
export const newHighlightId = (): string => `h${Date.now().toString(36)}${(seq++).toString(36)}${Math.random().toString(36).slice(2, 6)}`;

const clamp01 = (v: number) => Math.min(Math.max(v, 0), 1);

/** Rectangle: four finite numbers (zod rejects NaN and Infinity). */
const boxSchema: z.ZodType<Box> = z.tuple([z.number(), z.number(), z.number(), z.number()]);

/**
 * Data-salvage rules for each field of a highlight read from disk (the shape is the `Highlight` type generated from the schema; `satisfies` forces
 * every field of that type to have a rule). Fields that decide whether the item is kept or dropped (`id`, `side`, `page`, `color`) have no
 * fallback value; any other field with the wrong type falls back to its default. `rects` accepts anything so each box is filtered on its own
 * (bad boxes are dropped, the highlight is kept). The generated `NotesFileSchema` is not used: it rejects the whole file instead of fixing field by field.
 */
const highlightSchema = z.object({
  id: z.string().min(1),
  side: z.enum(["src", "dst"]),
  page: z.number().refine((n) => Number.isInteger(n) && n >= 1),
  color: z.enum(HIGHLIGHT_COLORS),
  rects: z.array(z.unknown()).catch([]),
  paragraph_id: z.string().catch(""),
  text: z.string().catch(""),
  offset: z.number().catch(-1),
  note: z.string().min(1).optional().catch(undefined),
  created_at: z.string().catch(() => new Date(0).toISOString()),
  needs_review: z.literal(true).optional().catch(undefined),
} satisfies Record<keyof Highlight, z.ZodType>);

/** Validate data read from notes.json: drop malformed items, normalize rectangles to 0..1. Never throws. */
export function sanitizeNotes(raw: unknown): Highlight[] {
  const list = raw && typeof raw === "object" && Array.isArray((raw as NotesFile).highlights) ? (raw as NotesFile).highlights : [];
  const out: Highlight[] = [];
  const seen = new Set<string>();
  for (const item of list as unknown[]) {
    const parsed = highlightSchema.safeParse(item);
    if (!parsed.success || seen.has(parsed.data.id)) continue;
    const h = parsed.data;
    const rects: Box[] = [];
    for (const r of h.rects) {
      const box = boxSchema.safeParse(r);
      if (box.success) rects.push(box.data.map(clamp01) as Box);
    }
    seen.add(h.id);
    out.push({
      id: h.id,
      paragraph_id: h.paragraph_id,
      side: h.side,
      page: h.page,
      color: h.color,
      rects: rects.slice(0, MAX_RECTS),
      text: h.text,
      offset: h.offset,
      ...(h.note ? { note: h.note } : {}),
      created_at: h.created_at,
      ...(h.needs_review ? { needs_review: true } : {}),
    });
  }
  return out;
}

/** Sort by page, then by position top to bottom, then by creation time (the Notes tab list). */
export function sortHighlights(list: readonly Highlight[]): Highlight[] {
  const top = (h: Highlight) => (h.rects.length ? Math.min(...h.rects.map((r) => r[1])) : 0);
  return [...list].sort((a, b) => a.page - b.page || top(a) - top(b) || a.created_at.localeCompare(b.created_at));
}

/** Two highlights in the same place (same side, page, paragraph, text and position): pressing Highlight twice does not create a duplicate. */
export function sameSpot(a: Pick<Highlight, "side" | "page" | "paragraph_id" | "text" | "offset" | "rects">, b: typeof a): boolean {
  if (a.side !== b.side || a.page !== b.page || a.paragraph_id !== b.paragraph_id || a.text !== b.text) return false;
  if (a.offset >= 0 || b.offset >= 0) return a.offset === b.offset;
  // position within the paragraph unknown: compare the first rectangle
  const ra = a.rects[0];
  const rb = b.rects[0];
  return !!ra && !!rb && ra.every((v, i) => Math.abs(v - rb[i]) < 0.002);
}

export type NewHighlight = Pick<Highlight, "paragraph_id" | "side" | "page" | "color" | "rects" | "text" | "offset"> & { note?: string };

export class NotesStore extends SidecarList<Highlight> {
  constructor(outDir: string, onError: (message: string) => void, io: NotesIO = defaultIO) {
    super(
      {
        outDir,
        label: "ghi chú (notes.json)",
        load: async (dir) => (await io.load(dir)) ?? emptySidecar.notes(),
        save: (dir, highlights) => io.save(dir, { version: 2, highlights }),
        sanitize: sanitizeNotes,
        onError,
        rejectOverBudget: true,
      },
      { status: "loading", items: [], error: null },
    );
  }

  /** Add a highlight; if one already exists in the same place, return it (attaching the note if the new one has one). Null when it cannot be added. */
  add(input: NewHighlight): Highlight | null {
    const text = cleanText(input.text).slice(0, MAX_TEXT);
    const rects = input.rects.slice(0, MAX_RECTS).map((b) => b.map(clamp01) as Box);
    if (!text && !rects.length) return null;
    const draft: Highlight = {
      id: newHighlightId(),
      paragraph_id: input.paragraph_id,
      side: input.side,
      page: input.page,
      color: input.color,
      rects,
      text,
      offset: input.offset,
      created_at: new Date().toISOString(),
      ...(input.note?.trim() ? { note: input.note.trim().slice(0, MAX_NOTE) } : {}),
    };
    let result: Highlight | null = draft;
    const ok = this.apply((list) => {
      const existing = list.find((h) => sameSpot(h, draft));
      if (existing) {
        result = existing;
        if (!draft.note || existing.note) return list;
        const merged = { ...existing, note: draft.note };
        result = merged;
        return list.map((h) => (h.id === existing.id ? merged : h));
      }
      if (list.length >= MAX_HIGHLIGHTS) {
        result = null;
        this.opts.onError(`Tài liệu đã có ${MAX_HIGHLIGHTS} highlight; xóa bớt để thêm mới.`);
        return list;
      }
      return [...list, draft];
    });
    return ok ? result : null;
  }

  /** Edit the note; an empty string removes the note (the highlight stays). */
  setNote(id: string, note: string): void {
    const clean = note.trim().slice(0, MAX_NOTE);
    this.apply((list) => {
      const h = list.find((x) => x.id === id);
      if (!h || (h.note ?? "") === clean) return list;
      return list.map((x) => {
        if (x.id !== id) return x;
        const { note: _old, ...rest } = x;
        return clean ? { ...rest, note: clean } : rest;
      });
    });
  }

  /** Change a highlight's color; returns false if it cannot be applied (highlight gone, broken file). */
  setColor(id: string, color: HighlightColor): boolean {
    if (!this.items.some((h) => h.id === id)) return false;
    return this.apply((list) =>
      list.some((h) => h.id === id && h.color !== color) ? list.map((h) => (h.id === id ? { ...h, color } : h)) : list,
    );
  }

  remove(id: string): void {
    this.apply((list) => (list.some((h) => h.id === id) ? list.filter((h) => h.id !== id) : list));
  }

  /**
   * Restore exactly one removed highlight (Undo), at its old `index` if still valid. Returns false if the same id already exists again
   * (no overwrite) or it cannot be applied.
   */
  reinstate(h: Highlight, index = Number.POSITIVE_INFINITY): boolean {
    if (this.items.some((x) => x.id === h.id)) return false;
    return this.apply((list) => {
      if (list.some((x) => x.id === h.id)) return list;
      const at = Math.max(0, Math.min(index, list.length));
      return [...list.slice(0, at), h, ...list.slice(at)];
    });
  }

  /** Replace the whole list (after rebinding). */
  replaceAll(next: Highlight[]): void {
    this.apply(() => next);
  }
}

/** The part of the selection on one page (display frame) with the text of that part. */
export interface SelectedPart {
  page: number;
  rects: Box[];
  rotation: PageText["rotation"];
  text: string;
}

/**
 * Highlights for a selection: one highlight per page (selections can span pages), attached to the paragraph holding most of the selected part
 * on that page. Without a map (the core could not build one) the highlight is still saved per page with an empty `paragraph_id` and `offset` -1.
 * Every highlight gets color `color`; `note` is attached to the highlight of the page with the most selected text.
 */
export async function highlightsFromSelection(
  side: Side,
  parts: readonly SelectedPart[],
  map: ParagraphMap | null,
  pageText: (side: Side, page: number) => Promise<PageText | null>,
  color: HighlightColor,
  note?: string,
): Promise<NewHighlight[]> {
  const usable = parts.filter((p) => p.rects.length && cleanText(p.text));
  const main = usable.reduce((best, p, i) => (cleanText(p.text).length > cleanText(usable[best].text).length ? i : best), 0);
  const out: NewHighlight[] = [];
  for (const [i, part] of usable.entries()) {
    const text = cleanText(part.text);
    const para = map?.fromSelection(side, [part]) ?? null;
    let offset = -1;
    if (para) {
      const paraText = paragraphText(para, side);
      // only read the page text when the text occurs several times in the paragraph
      const page = findAll(paraText, text).length > 1 ? await pageText(side, part.page) : null;
      offset = locateOffset(paraText, text, part.rects, page, map!.boxes(para, side));
    }
    out.push({
      paragraph_id: para?.id ?? "",
      side,
      page: part.page,
      color,
      rects: mergeRects(part.rects),
      text,
      offset,
      ...(note && i === main ? { note } : {}),
    });
  }
  return out;
}

/** A highlight covering at least this share of a paragraph's text marks the paragraph; a shorter one marks some words of it. */
const WHOLE_SHARE = 0.8;

/** The highlight that marks the whole of `paragraph`, on either side; one with a note wins. */
export function paragraphHighlight(items: readonly Highlight[], paragraph: ParagraphRecord): Highlight | null {
  const whole = items.filter(
    (h) => h.paragraph_id === paragraph.id && h.text.length >= paragraphText(paragraph, h.side).length * WHOLE_SHARE,
  );
  return whole.find((h) => h.note) ?? whole[0] ?? null;
}

/** A highlight of `words` inside `paragraph`, placed from the page text; null when they cannot be found on the page. */
export async function highlightOfWords(
  words: string,
  side: Side,
  paragraph: ParagraphRecord,
  map: ParagraphMap,
  pageText: (side: Side, page: number) => Promise<PageText | null>,
  color: HighlightColor,
): Promise<NewHighlight | null> {
  const text = cleanText(words);
  const at = findAll(paragraphText(paragraph, side), text)[0];
  const page = at ? await pageText(side, paragraph.page) : null;
  if (!at || !page) return null;
  const occurrences = occurrenceRects(spansIn(page.spans, map.boxes(paragraph, side)), text);
  if (!occurrences.length) return null;
  return {
    paragraph_id: paragraph.id,
    side,
    page: paragraph.page,
    color,
    rects: mergeRects(occurrences[0]).slice(0, MAX_RECTS),
    text,
    offset: at[0],
  };
}

/** Paragraph on page `page` whose text on side `side` contains `text`; with several, take the one overlapping `rects` the most. */
function findParagraphByText(map: ParagraphMap, side: Side, page: number, text: string, rects: Box[], rotation: PageText["rotation"]) {
  const hits = map.onPage(page).filter((p) => findAll(paragraphText(p, side), text).length > 0);
  if (hits.length <= 1) return hits[0] ?? null;
  return map.fromSelection(side, [{ page, rects, rotation }]) ?? hits[0];
}

/** Result of rebinding one highlight. */
export interface RebindResult {
  highlight: Highlight;
  changed: boolean;
}

/**
 * Rebind a highlight to the new paragraph map.
 *
 * - `oldMap` present and the paragraph's text on that side is unchanged: keep as is.
 * - Source side: source text does not change on rebuild; only update the paragraph id if the old one is gone (found again by text on the same page).
 * - Translation side: find `text` again in the new `dst_text`, take the occurrence closest to the old `offset`, recompute the rectangles from
 *   the page text (`page`). If the text is not found (or the boxes cannot be computed), turn it into a whole-paragraph highlight (`dst_boxes`)
 *   and set `needs_review`. Paragraph gone entirely: keep the old boxes and set `needs_review`.
 */
export function rebindOne(h: Highlight, map: ParagraphMap, page: PageText | null, oldMap?: ParagraphMap | null): RebindResult {
  const r = rebindCore(h, map, page, oldMap);
  // compare the content too: rebinding several times in a row (same map) must not count as a change
  return r.highlight === h || JSON.stringify(r.highlight) === JSON.stringify(h) ? { highlight: h, changed: false } : r;
}

function rebindCore(h: Highlight, map: ParagraphMap, page: PageText | null, oldMap?: ParagraphMap | null): RebindResult {
  const same = { highlight: h, changed: false };
  const rotation = page?.rotation ?? 0;
  const cur = map.byId(h.paragraph_id);
  const old = oldMap?.byId(h.paragraph_id) ?? null;
  if (cur && old && paragraphText(cur, h.side) === paragraphText(old, h.side)) return same;

  if (h.side === "src") {
    if (cur) return same;
    const found = h.text ? findParagraphByText(map, "src", h.page, h.text, h.rects, rotation) : null;
    if (found) {
      const offset = findNearest(paragraphText(found, "src"), h.text, h.offset)?.[0] ?? -1;
      return { highlight: { ...h, paragraph_id: found.id, offset }, changed: true };
    }
    // highlight made when there was no map: nothing to compare, keep as is
    return h.paragraph_id && !h.needs_review ? { highlight: { ...h, needs_review: true }, changed: true } : same;
  }

  const para = cur ?? (h.text ? findParagraphByText(map, "dst", h.page, h.text, h.rects, rotation) : null);
  if (!para) return h.paragraph_id && !h.needs_review ? { highlight: { ...h, needs_review: true }, changed: true } : same;

  const dst = paragraphText(para, "dst");
  const whole = (): RebindResult => ({
    highlight: {
      ...h,
      paragraph_id: para.id,
      page: para.page,
      rects: para.dst_boxes.map((b) => rotateBox(b, rotation)),
      needs_review: true,
    },
    changed: true,
  });
  const all = h.text ? findAll(dst, h.text) : [];
  if (!all.length) return whole();
  // no old map to compare with: if the text is still in its old place in the paragraph, keep as is
  if (!old && para.id === h.paragraph_id && all.some((m) => m[0] === h.offset)) return same;
  const near = findNearest(dst, h.text, h.offset)!;
  const k = all.findIndex((m) => m[0] === near[0]);
  if (!page) return whole();
  const shown = para.dst_boxes.map((b) => rotateBox(b, rotation));
  const occ = occurrenceRects(spansIn(page.spans, shown), h.text);
  if (!occ.length) return whole();
  const rects = mergeRects(occ[Math.min(k, occ.length - 1)]).slice(0, MAX_RECTS);
  const { needs_review: _drop, ...rest } = h;
  return { highlight: { ...rest, paragraph_id: para.id, page: para.page, offset: near[0], rects }, changed: true };
}

/**
 * Rebind every highlight to the new map. `pageText(side, page)` returns the page text in the NEW PDF (null if unreadable);
 * each page is asked only once. Returns the new list and a flag saying whether anything changed (no change means no file write).
 */
export async function rebindHighlights(
  highlights: readonly Highlight[],
  map: ParagraphMap,
  pageText: (side: Side, page: number) => Promise<PageText | null>,
  oldMap?: ParagraphMap | null,
): Promise<{ highlights: Highlight[]; changed: boolean }> {
  const cache = new Map<string, Promise<PageText | null>>();
  const textOf = (side: Side, page: number) => {
    const key = `${side}:${page}`;
    if (!cache.has(key))
      cache.set(
        key,
        pageText(side, page).catch(() => null),
      );
    return cache.get(key)!;
  };
  let changed = false;
  const out: Highlight[] = [];
  for (const h of highlights) {
    // only read page text when really needed (translation side with a changed paragraph)
    const quick = rebindCore(h, map, null, oldMap);
    const needsLayout =
      h.side === "dst" && quick.highlight !== h && !!quick.highlight.needs_review && !!map.byId(quick.highlight.paragraph_id);
    const r = needsLayout ? rebindOne(h, map, await textOf("dst", h.page), oldMap) : rebindOne(h, map, null, oldMap);
    changed ||= r.changed;
    out.push(r.highlight);
  }
  return { highlights: out, changed };
}
