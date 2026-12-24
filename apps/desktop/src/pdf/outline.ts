import type { PDFDocumentProxy } from "pdfjs-dist";
import type { ParagraphRecord } from "../translate/sidecar";
import { has, type PageSet } from "./page-set";
import type { ParagraphMap } from "./parmap";

export interface OutlineNode {
  title: string;
  /** Page number (1-based) the entry points to; null when the entry is an external link or the destination cannot be resolved. */
  page: number | null;
  /** Destination is mid-page (further than `MID_PAGE_FRACTION` from the top): this entry starts mid-way through `page`, so that page also holds the end of the previous entry. */
  midPage?: boolean;
  /** Entry generated from a heading of the paragraph map: clicking it jumps to exactly that paragraph. */
  paragraphId?: string;
  children: OutlineNode[];
}

/** A destination further than this from the top of the page (as a fraction of page height) counts as starting mid-page. */
export const MID_PAGE_FRACTION = 0.15;

interface RawOutlineItem {
  title: string;
  dest: string | unknown[] | null;
  items?: RawOutlineItem[];
}

/** An outline destination can be a name (named destination) or an array [ref, /XYZ, left, top, zoom]; ref is an object or a page number. */
async function pageOf(doc: PDFDocumentProxy, dest: RawOutlineItem["dest"]): Promise<{ page: number; midPage: boolean } | null> {
  try {
    const resolved = typeof dest === "string" ? await doc.getDestination(dest) : dest;
    if (!Array.isArray(resolved) || resolved.length === 0) return null;
    const target = resolved[0];
    let page: number | null = null;
    if (typeof target === "number") page = target + 1;
    else if (target && typeof target === "object")
      page = (await doc.getPageIndex(target as Parameters<PDFDocumentProxy["getPageIndex"]>[0])) + 1;
    if (page === null) return null;
    return { page, midPage: await startsMidPage(doc, page, resolved) };
  } catch {
    // a broken destination still shows the entry, it just cannot be clicked to jump
  }
  return null;
}

/** A /XYZ or /FitH destination has a top coordinate: more than `MID_PAGE_FRACTION` of the page height below the top means the entry starts mid-page. */
async function startsMidPage(doc: PDFDocumentProxy, page: number, dest: unknown[]): Promise<boolean> {
  const kind = (dest[1] as { name?: string } | null)?.name;
  const top = kind === "XYZ" ? dest[3] : kind === "FitH" || kind === "FitBH" ? dest[2] : null;
  if (typeof top !== "number") return false;
  try {
    const [, y0, , y1] = (await doc.getPage(page)).view;
    return y1 > y0 && (y1 - top) / (y1 - y0) > MID_PAGE_FRACTION;
  } catch {
    return false;
  }
}

async function convert(doc: PDFDocumentProxy, items: RawOutlineItem[]): Promise<OutlineNode[]> {
  return Promise.all(
    items.map(async (item) => {
      const at = await pageOf(doc, item.dest);
      return {
        title: item.title.trim() || "(không có tiêu đề)",
        page: at?.page ?? null,
        ...(at?.midPage ? { midPage: true } : {}),
        children: await convert(doc, item.items ?? []),
      };
    }),
  );
}

export async function loadOutline(doc: PDFDocumentProxy): Promise<OutlineNode[]> {
  const raw = (await doc.getOutline()) as RawOutlineItem[] | null;
  return raw?.length ? convert(doc, raw) : [];
}

/** Take the outline of the translation; fall back to the original's when it has none. */
export async function loadOutlineWithFallback(primary: PDFDocumentProxy | null, fallback: PDFDocumentProxy | null): Promise<OutlineNode[]> {
  if (primary) {
    const own = await loadOutline(primary);
    if (own.length) return own;
  }
  return fallback ? loadOutline(fallback) : [];
}

export function flatten(nodes: OutlineNode[]): OutlineNode[] {
  return nodes.flatMap((n) => [n, ...flatten(n.children)]);
}

/** Current entry: the last entry in document order whose page does not exceed the current page. */
export function activeNode(nodes: OutlineNode[], page: number): OutlineNode | null {
  let active: OutlineNode | null = null;
  for (const n of flatten(nodes)) if (n.page !== null && n.page <= page) active = n;
  return active;
}

// ---------- Generated outline (PDF without an outline) ----------

/** Section number at the start of a heading: "3", "3.1", "A.2" (letters only with a sub-number, so "A Simple Model" is not taken as section A). */
const SECTION_NUMBER = /^(?:(\d{1,3})((?:\.\d{1,3})*)|[A-Z]((?:\.\d{1,3})+))\.?\s+\S/u;

/** Heading level from its section number ("3" is 1, "3.1" is 2); null when unnumbered. */
export function sectionDepth(text: string): number | null {
  const m = SECTION_NUMBER.exec(text.trim());
  if (!m) return null;
  const subs = m[1] !== undefined ? m[2] : m[3];
  return 1 + (subs.match(/\./g)?.length ?? 0);
}

const cleanTitle = (s: string) => s.replace(/\s+/gu, " ").trim();

/**
 * Outline from the `layout_label: "title"` paragraphs of the paragraph map, only on the pages in `pages` (translated pages). The entry
 * title is the translation (the source text when empty). The level comes from the source's section number ("3.1" is a child of "3");
 * unnumbered headings are level 1. Two consecutive heading paragraphs on the same page where the second is unnumbered and sits right
 * below the first (a long heading split per line by BabelDOC) are merged into one entry.
 */
export function outlineFromTitles(paragraphs: readonly ParagraphRecord[], pages: (page: number) => boolean): OutlineNode[] {
  const entries: { record: ParagraphRecord; index: number; src: string; dst: string; depth: number }[] = [];
  paragraphs.forEach((record, index) => {
    if (record.layout_label !== "title" || record.kind !== "body" || !pages(record.page)) return;
    const src = cleanTitle(record.src_text);
    const dst = cleanTitle(record.dst_text) || src;
    if (!dst) return;
    const depth = sectionDepth(src);
    const prev = entries[entries.length - 1];
    if (prev && depth === null && prev.index === index - 1 && prev.record.page === record.page) {
      const box = prev.record.src_box;
      const gap = record.src_box[1] - box[3];
      if (gap >= -0.002 && gap < Math.max(box[3] - box[1], 0.005)) {
        prev.src = `${prev.src} ${src}`;
        prev.dst = `${prev.dst} ${dst}`;
        prev.index = index;
        return;
      }
    }
    entries.push({ record, index, src, dst, depth: depth ?? 1 });
  });
  const roots: OutlineNode[] = [];
  const stack: { depth: number; node: OutlineNode }[] = [];
  for (const e of entries) {
    const node: OutlineNode = { title: e.dst, page: e.record.page, paragraphId: e.record.id, children: [] };
    while (stack.length && stack[stack.length - 1].depth >= e.depth) stack.pop();
    (stack.length ? stack[stack.length - 1].node.children : roots).push(node);
    stack.push({ depth: e.depth, node });
  }
  return roots;
}

/** The part of a PDF.js text item (`TextItem`) that heading detection needs. */
export interface TextItemLike {
  str: string;
  /** Matrix [a, b, c, d, e, f] of the text on the page. */
  transform: number[];
}

/** Text at least this many times larger than body text (and at least 1pt larger) counts as a heading. */
export const HEADING_SIZE_RATIO = 1.2;
const HEADING_MAX_CHARS = 120;

interface Line {
  page: number;
  size: number;
  y: number;
  text: string;
}

/** Group text items of the same size on the same baseline into lines; drop rotated text (vertical text in margins, figure axis labels). */
function linesOf(page: number, items: readonly TextItemLike[]): Line[] {
  const lines: Line[] = [];
  for (const item of items) {
    const [a, b, c, d, , y] = item.transform;
    if (!item.str || Math.abs(b) > 1e-3 || Math.abs(c) > 1e-3 || a <= 0) continue;
    const size = Math.round(Math.abs(d) * 2) / 2;
    if (!size) continue;
    const last = lines[lines.length - 1];
    if (last && Math.abs(last.size - size) < 0.6 && Math.abs(last.y - y) < size * 0.3) last.text += item.str;
    else lines.push({ page, size, y, text: item.str });
  }
  for (const l of lines) l.text = cleanTitle(l.text);
  return lines.filter((l) => l.text);
}

/**
 * Level-1 outline detected from font size on the PDF.js text layer, for pages without a paragraph map: the body size is the size with
 * the most characters; a line with text more than `HEADING_SIZE_RATIO` times larger is a heading. Adjacent heading lines of the same
 * size are merged (a long two-line heading).
 */
export function headingsFromText(pages: readonly { page: number; items: readonly TextItemLike[] }[]): OutlineNode[] {
  const lines = pages.flatMap((p) => linesOf(p.page, p.items));
  const weight = new Map<number, number>();
  for (const l of lines) weight.set(l.size, (weight.get(l.size) ?? 0) + l.text.length);
  let body = 0;
  let best = -1;
  for (const [size, chars] of weight) if (chars > best || (chars === best && size < body)) [body, best] = [size, chars];
  if (!body) return [];
  const out: OutlineNode[] = [];
  let prev: Line | null = null;
  for (const l of lines) {
    const heading =
      l.size >= body * HEADING_SIZE_RATIO && l.size - body >= 1 && /\p{L}/u.test(l.text) && l.text.length <= HEADING_MAX_CHARS;
    if (!heading) {
      prev = null;
      continue;
    }
    const last = out[out.length - 1];
    if (
      prev &&
      last &&
      prev.page === l.page &&
      Math.abs(prev.size - l.size) < 0.6 &&
      Math.abs(prev.y - l.y) < l.size * 1.6 &&
      last.title.length + l.text.length <= HEADING_MAX_CHARS
    ) {
      last.title = `${last.title} ${l.text}`;
    } else out.push({ title: l.text, page: l.page, children: [] });
    prev = l;
  }
  return out;
}

/** Maximum number of pages whose text is read for heading detection (very thick books only scan the beginning). */
export const MAX_SCAN_PAGES = 1500;

export interface ReaderOutline {
  nodes: OutlineNode[];
  /** Outline generated by the app (PDF without an outline): the UI labels it "tự tạo" (generated). */
  generated: boolean;
}

export interface GeneratedOutlineInput {
  /** Paragraph map of the open translation; null when there is no translation or no map. */
  map: ParagraphMap | null;
  /** Translated pages; null means the whole document (when there is a map). */
  translated: PageSet | null;
}

/**
 * Outline for the sidebar: the translation's outline, else the original's (`fallback`). When neither has one, generate it: translated
 * pages take headings from the paragraph map (with sub-entries), untranslated pages are detected by font size on `fallback` (level 1
 * only). The chapter list of incremental translation does not use this function (`chapters.ts` only reads the real outline), so chapter
 * IDs do not change with the detection threshold.
 */
export async function loadReaderOutline(
  primary: PDFDocumentProxy | null,
  fallback: PDFDocumentProxy | null,
  auto: GeneratedOutlineInput | null,
): Promise<ReaderOutline> {
  const own = await loadOutlineWithFallback(primary, fallback);
  if (own.length || !auto) return { nodes: own, generated: false };
  const doc = fallback ?? primary;
  if (!doc) return { nodes: [], generated: false };
  const { map, translated } = auto;
  const isTranslated = (page: number) => !!map && (translated === null || has(translated, page));
  const titled = map ? outlineFromTitles(map.file.paragraphs, isTranslated) : [];
  const scan: { page: number; items: TextItemLike[] }[] = [];
  for (let page = 1; page <= Math.min(doc.numPages, MAX_SCAN_PAGES); page++) {
    if (isTranslated(page)) continue;
    try {
      const content = await (await doc.getPage(page)).getTextContent();
      scan.push({ page, items: content.items.flatMap((i) => ("str" in i ? [{ str: i.str, transform: i.transform as number[] }] : [])) });
    } catch (error) {
      console.warn(`Không đọc được chữ trang ${page} để dò mục lục:`, error);
    }
  }
  const nodes = [...titled, ...headingsFromText(scan)].sort((a, b) => (a.page ?? 0) - (b.page ?? 0));
  return { nodes, generated: nodes.length > 0 };
}
