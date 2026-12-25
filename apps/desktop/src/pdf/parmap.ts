// The core's paragraph map `paragraphs.json`: look up paragraphs by click point and by selection, and find the matching paragraph on the other side.
// Pure logic, no DOM; reader.ts handles drawing and events.
//
// Two coordinate frames, both normalized 0..1 with the origin at the top left:
// - map frame: the UNROTATED CropBox (as the core writes it, see packages/core/src/twinlex/parmap.py `normalize_box`);
// - display frame: the page as PDF.js draws it, with /Rotate applied. Click points, selections and highlight rectangles
//   (notes.json, matching `annotate.py` `_to_page`) are all in this frame.
// `rotateBox`/`unrotateBox` convert between the two frames.
import type { Side } from "../translate/assist";
import type { Box, ParagraphMapFile, ParagraphRecord } from "../translate/sidecar";

export type Rotation = 0 | 90 | 180 | 270;

/** PDF.js display rotation (degrees, may be negative or ≥ 360) reduced to one of four values. */
export function normalizeRotation(deg: number): Rotation {
  const r = (((Math.round(deg / 90) * 90) % 360) + 360) % 360;
  return r as Rotation;
}

/** Point (u, v) in the unrotated frame → display frame when the page is rotated `rotation` degrees clockwise (the /Rotate convention). */
export function rotatePoint(u: number, v: number, rotation: Rotation): [number, number] {
  switch (rotation) {
    case 0:
      return [u, v];
    case 90:
      return [1 - v, u];
    case 180:
      return [1 - u, 1 - v];
    case 270:
      return [v, 1 - u];
  }
}

/** Inverse of `rotatePoint`: point in the display frame → unrotated frame. */
export function unrotatePoint(x: number, y: number, rotation: Rotation): [number, number] {
  switch (rotation) {
    case 0:
      return [x, y];
    case 90:
      return [y, 1 - x];
    case 180:
      return [1 - x, 1 - y];
    case 270:
      return [1 - y, x];
  }
}

function boxFromPoints(a: [number, number], b: [number, number]): Box {
  return [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[0], b[0]), Math.max(a[1], b[1])];
}

/** Box in the unrotated frame (map) → display frame. */
export const rotateBox = (box: Box, rotation: Rotation): Box =>
  boxFromPoints(rotatePoint(box[0], box[1], rotation), rotatePoint(box[2], box[3], rotation));

/** Display-frame box → unrotated frame. */
export const unrotateBox = (box: Box, rotation: Rotation): Box =>
  boxFromPoints(unrotatePoint(box[0], box[1], rotation), unrotatePoint(box[2], box[3], rotation));

export const boxArea = (b: Box): number => Math.max(0, b[2] - b[0]) * Math.max(0, b[3] - b[1]);

export function intersectArea(a: Box, b: Box): number {
  return Math.max(0, Math.min(a[2], b[2]) - Math.max(a[0], b[0])) * Math.max(0, Math.min(a[3], b[3]) - Math.max(a[1], b[1]));
}

export const containsPoint = (b: Box, x: number, y: number, pad = 0): boolean =>
  x >= b[0] - pad && x <= b[2] + pad && y >= b[1] - pad && y <= b[3] + pad;

/**
 * Merge the rectangles of a selection: two rectangles on the same line (vertical overlap ≥ half of the shorter one)
 * and horizontally close (gap ≤ `gap`) become one. Empty rectangles are dropped. The result is ordered top to bottom, left to right.
 */
export function mergeRects(rects: Box[], gap = 0.01): Box[] {
  const sorted = rects.filter((r) => r[2] - r[0] > 1e-4 && r[3] - r[1] > 1e-4).sort((a, b) => a[1] - b[1] || a[0] - b[0]);
  const out: Box[] = [];
  for (const r of sorted) {
    const last = out.find((o) => {
      const overlap = Math.min(o[3], r[3]) - Math.max(o[1], r[1]);
      const minH = Math.min(o[3] - o[1], r[3] - r[1]);
      return overlap >= minH / 2 && r[0] <= o[2] + gap && r[2] >= o[0] - gap;
    });
    if (last) {
      last[0] = Math.min(last[0], r[0]);
      last[1] = Math.min(last[1], r[1]);
      last[2] = Math.max(last[2], r[2]);
      last[3] = Math.max(last[3], r[3]);
    } else out.push([...r] as Box);
  }
  return out.sort((a, b) => a[1] - b[1] || a[0] - b[0]);
}

const isBox = (v: unknown): v is Box =>
  Array.isArray(v) && v.length === 4 && v.every((n) => typeof n === "number" && Number.isFinite(n)) && v[2] >= v[0] && v[3] >= v[1];

/**
 * Validate `paragraphs.json` read from disk (the file may be stale, corrupt or hand-edited): keep well-formed paragraphs, drop the rest.
 * Returns null if the whole file is malformed.
 */
export function parseParagraphMap(raw: unknown): ParagraphMapFile | null {
  if (!raw || typeof raw !== "object") return null;
  const file = raw as Record<string, unknown>;
  if (file.version !== 1 || !Array.isArray(file.paragraphs)) return null;
  const seen = new Set<string>();
  const paragraphs: ParagraphRecord[] = [];
  for (const p of file.paragraphs as unknown[]) {
    if (!p || typeof p !== "object") continue;
    const r = p as Record<string, unknown>;
    if (typeof r.id !== "string" || !r.id || seen.has(r.id)) continue;
    if (typeof r.page !== "number" || !Number.isInteger(r.page) || r.page < 1) continue;
    if (!isBox(r.src_box)) continue;
    if (typeof r.source_key !== "string" || !r.source_key) continue;
    const dst = Array.isArray(r.dst_boxes) ? r.dst_boxes.filter(isBox) : [];
    seen.add(r.id);
    paragraphs.push({
      id: r.id,
      page: r.page,
      kind: r.kind === "toc" || r.kind === "image" ? r.kind : "body",
      layout_label: typeof r.layout_label === "string" && r.layout_label ? r.layout_label : null,
      src_box: r.src_box,
      dst_boxes: dst.length ? dst : [r.src_box],
      src_text: typeof r.src_text === "string" ? r.src_text : "",
      dst_text: typeof r.dst_text === "string" ? r.dst_text : "",
      source_key: r.source_key,
      src_raw: typeof r.src_raw === "string" ? r.src_raw : "",
      dst_raw: typeof r.dst_raw === "string" ? r.dst_raw : "",
    });
  }
  return {
    version: 1,
    source_pdf: typeof file.source_pdf === "string" ? file.source_pdf : "",
    run_started_at: typeof file.run_started_at === "string" ? file.run_started_at : "",
    book_rev: typeof file.book_rev === "number" ? file.book_rev : 0,
    paragraphs,
  };
}

/** The part of a selection on one page: rectangles in the display frame and that page's rotation. */
export interface SelectionPart {
  page: number;
  rects: Box[];
  rotation: Rotation;
}

/** A paragraph and its boxes on one side, in the unrotated frame. */
export interface ParagraphPlace {
  record: ParagraphRecord;
  page: number;
  boxes: Box[];
}

/** The paragraph's text on one side, NFC-normalized (`offset` is computed on this string). */
export const paragraphText = (p: { src_text: string; dst_text: string }, side: Side): string =>
  (side === "src" ? p.src_text : p.dst_text).normalize("NFC");

export const otherSide = (side: Side): Side => (side === "src" ? "dst" : "src");

/** Tolerance for clicks right at the edge of a paragraph box (BabelDOC boxes hug the text tightly). */
const HIT_PAD = 0.004;

export class ParagraphMap {
  readonly file: ParagraphMapFile;
  private readonly ids = new Map<string, ParagraphRecord>();
  private readonly pages = new Map<number, ParagraphRecord[]>();
  /** Paragraphs by source text, in map order: an edit belongs to a source text, so it changes every paragraph that repeats it. */
  readonly bySourceKey: ReadonlyMap<string, readonly ParagraphRecord[]>;

  constructor(file: ParagraphMapFile) {
    this.file = file;
    const byKey = new Map<string, ParagraphRecord[]>();
    this.bySourceKey = byKey;
    for (const p of file.paragraphs) {
      this.ids.set(p.id, p);
      if (p.source_key) {
        const same = byKey.get(p.source_key);
        if (same) same.push(p);
        else byKey.set(p.source_key, [p]);
      }
      const list = this.pages.get(p.page) ?? [];
      list.push(p);
      this.pages.set(p.page, list);
    }
  }

  get size(): number {
    return this.ids.size;
  }

  byId(id: string | undefined | null): ParagraphRecord | null {
    return (id && this.ids.get(id)) || null;
  }

  onPage(page: number): ParagraphRecord[] {
    return this.pages.get(page) ?? [];
  }

  /** Paragraph of page `page` whose source box overlaps `box` (map frame) the most, or null when none does; the core joins a whole-book
   *  search hit to its paragraph the same way (`book_index.attach_paragraphs`). */
  overlapping(page: number, box: Box): ParagraphRecord | null {
    let best: ParagraphRecord | null = null;
    let bestArea = 0;
    for (const p of this.onPage(page)) {
      const area = intersectArea(p.src_box, box);
      if (area > bestArea) {
        best = p;
        bestArea = area;
      }
    }
    return best;
  }

  /** Boxes of a paragraph on one side (unrotated frame). A paragraph and its translation are on the same page number in both PDFs. */
  boxes(record: ParagraphRecord, side: Side): Box[] {
    return side === "src" ? [record.src_box] : record.dst_boxes;
  }

  /**
   * Paragraph containing point (x, y) in the display frame of page `page` on side `side`. When several paragraphs overlap (an image page
   * box or a contents box covering regular boxes), take the one with the smallest box, because it is more specific.
   */
  hitTest(side: Side, page: number, x: number, y: number, rotation: Rotation = 0): ParagraphRecord | null {
    const [u, v] = unrotatePoint(x, y, rotation);
    let best: ParagraphRecord | null = null;
    let bestArea = Infinity;
    for (const p of this.onPage(page)) {
      for (const b of this.boxes(p, side)) {
        if (containsPoint(b, u, v, HIT_PAD) && boxArea(b) < bestArea) {
          best = p;
          bestArea = boxArea(b);
        }
      }
    }
    return best;
  }

  /**
   * Paragraph holding most of the selection (largest overlap area, summed over every page of the selection).
   * Null when the selection touches no paragraph.
   */
  fromSelection(side: Side, parts: SelectionPart[]): ParagraphRecord | null {
    const score = new Map<string, number>();
    for (const part of parts) {
      const rects = part.rects.map((r) => unrotateBox(r, part.rotation));
      for (const p of this.onPage(part.page)) {
        let area = 0;
        for (const b of this.boxes(p, side)) for (const r of rects) area += intersectArea(b, r);
        if (area > 0) score.set(p.id, (score.get(p.id) ?? 0) + area);
      }
    }
    let best: string | null = null;
    let bestScore = 0;
    for (const [id, s] of score) {
      if (s > bestScore) {
        best = id;
        bestScore = s;
      }
    }
    return this.byId(best);
  }

  /** Location of paragraph `id` on side `side` (called with the side opposite the selection, for cross-highlighting). */
  place(id: string, side: Side): ParagraphPlace | null {
    const record = this.byId(id);
    return record ? { record, page: record.page, boxes: this.boxes(record, side) } : null;
  }

  /** The matching paragraph on the other side of `from`. */
  counterpart(id: string, from: Side): ParagraphPlace | null {
    return this.place(id, otherSide(from));
  }
}
