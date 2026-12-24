// Chapters and sections of a book, computed from the PDF outline of the ORIGINAL (the translation may lose its outline after splicing), each section with its page range.
import type { OutlineNode } from "./outline";
import { count, fromRanges, intersect, type PageSet } from "./page-set";

export interface Chapter {
  /** Path in the tree: "0", "0.2"; "front" for the front matter. Stable as long as the outline does not change. */
  id: string;
  title: string;
  /** First and last page (1-based, both inclusive). */
  start: number;
  end: number;
  children: Chapter[];
}

export const FRONT_MATTER_TITLE = "Phần đầu sách";

interface Flat {
  node: OutlineNode;
  level: number;
  path: number[];
  start: number;
  end: number;
}

/** Outline tree without entries that have no page or a page outside [1, numPages]; children of a dropped entry are lifted to its level. */
function valid(nodes: OutlineNode[], numPages: number): OutlineNode[] {
  return nodes.flatMap((n) => {
    const children = valid(n.children, numPages);
    return n.page !== null && n.page >= 1 && n.page <= numPages ? [{ ...n, children }] : children;
  });
}

/**
 * Page range of each entry: from the entry's page up to before the page of the next entry at the same or a higher level. Boundary rules:
 *   - the next entry starts on the same page as this one: this entry has exactly that page (the page belongs to both entries);
 *   - the next entry starts mid-page (destination below the top of the page): that page also holds the end of this entry, so it belongs to both;
 *   - the last entry runs to the end of the book; pages before the first entry form the pseudo chapter "Phần đầu sách" (front matter).
 */
export function buildChapters(outline: OutlineNode[], numPages: number): Chapter[] {
  const tree = valid(outline, numPages);
  if (!tree.length || numPages < 1) return [];
  const flat: Flat[] = [];
  const walk = (nodes: OutlineNode[], level: number, path: number[]) =>
    nodes.forEach((node, i) => {
      flat.push({ node, level, path: [...path, i], start: node.page as number, end: numPages });
      walk(node.children, level + 1, [...path, i]);
    });
  walk(tree, 0, []);
  flat.forEach((cur, i) => {
    const next = flat.slice(i + 1).find((f) => f.level <= cur.level);
    if (!next) return;
    const nextPage = next.node.page as number;
    cur.end = nextPage <= cur.start ? cur.start : next.node.midPage ? nextPage : nextPage - 1;
  });
  const byPath = new Map<string, Chapter>(
    flat.map((f) => [f.path.join("."), { id: f.path.join("."), title: f.node.title, start: f.start, end: f.end, children: [] }]),
  );
  const roots: Chapter[] = [];
  for (const f of flat) {
    const ch = byPath.get(f.path.join("."))!;
    if (f.path.length === 1) roots.push(ch);
    else byPath.get(f.path.slice(0, -1).join("."))!.children.push(ch);
  }
  const first = flat[0];
  if (first.start > 1)
    roots.unshift({
      id: "front",
      title: FRONT_MATTER_TITLE,
      start: 1,
      end: first.node.midPage ? first.start : first.start - 1,
      children: [],
    });
  return roots;
}

export const chapterSet = (c: Pick<Chapter, "start" | "end">): PageSet => fromRanges([[c.start, c.end]]);

export type ChapterStatus = "done" | "partial" | "none";

/** Fully translated, partially translated or untranslated, based on the set of translated pages. */
export function chapterStatus(c: Pick<Chapter, "start" | "end">, translated: PageSet): ChapterStatus {
  const covered = count(intersect(chapterSet(c), translated));
  return covered === 0 ? "none" : covered === c.end - c.start + 1 ? "done" : "partial";
}

/** Level-1 entry containing page `page` (the latest-starting entry among those that contain it, so a page shared by two entries belongs to the later one). */
export function chapterOf(chapters: Chapter[], page: number): Chapter | null {
  let best: Chapter | null = null;
  for (const c of chapters) if (page >= c.start && page <= c.end && (!best || c.start >= best.start)) best = c;
  return best;
}
