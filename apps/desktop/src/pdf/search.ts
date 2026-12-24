import type { PDFDocumentProxy } from "pdfjs-dist";
import type { PdfPane } from "./viewer";

export type SearchPane = "left" | "right";

/** Values of `FindState` in pdf.js. */
const FIND_NOT_FOUND = 1;
const FIND_PENDING = 3;

/** Number of characters of context excerpted around a match in the result list. */
const BEFORE_CHARS = 40;
const AFTER_CHARS = 70;

/** One match: page, index within the page (same as pdf.js `matchIdx`) and the excerpt around it. */
export interface SearchResult {
  page: number;
  index: number;
  before: string;
  match: string;
  after: string;
}

export interface SearchSnapshot {
  query: string;
  pane: SearchPane;
  current: number;
  total: number;
  /** pending: counting; found; empty: no results; idle: not searched yet. */
  status: "idle" | "pending" | "found" | "empty";
  /** Matches in page order, with the same matching rules and the same count as pdf.js. */
  results: SearchResult[];
  /** Index in `results` of the match pdf.js has selected; -1 when none is selected. */
  active: number;
}

const NONE_SELECTED = { pageIdx: -1, matchIdx: -1 };

interface MatchesCount {
  current: number;
  total: number;
}

const IDLE: Omit<SearchSnapshot, "pane"> = { query: "", current: 0, total: 0, status: "idle", results: [], active: -1 };

/** Collapse whitespace (including newlines between text lines) into a single space for excerpts. */
const squash = (s: string) => s.replace(/\s+/g, " ");

/**
 * Excerpts for the matches of one page. `text` is the page text built exactly like pdf.js does (joining the items' `str`, adding "\n"
 * after items with `hasEOL`); `starts`, `lengths` are pdf.js `pageMatches`, `pageMatchesLength`, computed on that same string.
 */
export function pageResults(page: number, text: string, starts: readonly number[], lengths: readonly number[]): SearchResult[] {
  return starts.map((at, index) => {
    const len = lengths[index] ?? 0;
    const from = Math.max(0, at - BEFORE_CHARS);
    const to = Math.min(text.length, at + len + AFTER_CHARS);
    return {
      page,
      index,
      before: (from > 0 ? "…" : "") + squash(text.slice(from, at)).trimStart(),
      match: squash(text.slice(at, at + len)),
      after: squash(text.slice(at + len, to)).trimEnd() + (to < text.length ? "…" : ""),
    };
  });
}

/** Text of a page built exactly the way pdf.js builds it for searching (so positions in `pageMatches` apply to this string). */
async function readPageText(doc: PDFDocumentProxy, pageIdx: number): Promise<string> {
  const page = await doc.getPage(pageIdx + 1);
  const content = await page.getTextContent({ disableNormalization: true });
  const parts: string[] = [];
  for (const item of content.items) {
    if (!("str" in item)) continue;
    parts.push(item.str);
    if (item.hasEOL) parts.push("\n");
  }
  return parts.join("");
}

/**
 * Search in the viewer of the selected pane. The other pane follows to the result's page via scroll sync.
 * The translation pane matches Vietnamese diacritics exactly ("chú ý" differs from "chủ y"); the original pane uses pdf.js default matching.
 * The result list is taken from pdf.js's own matches (`pageMatches`), with excerpts from the page text.
 */
export class Search {
  private snap: SearchSnapshot = { ...IDLE, pane: "right" };
  private listeners = new Set<() => void>();
  /** Text of each page, keyed by document (changing the document drops the old cache automatically). */
  private texts = new WeakMap<PDFDocumentProxy, Map<number, Promise<string>>>();
  /** The latest result-list build; older builds discard their results. */
  private build = 0;
  private building = false;
  private rebuildAgain = false;
  /** The match the user clicked in the list, waiting for pdf.js to select up to its page. */
  private target: SearchResult | null = null;

  constructor(private readonly panes: Record<SearchPane, PdfPane>) {
    for (const side of ["left", "right"] as const) {
      const bus = panes[side].eventBus;
      bus.on("updatefindmatchescount", (e: { matchesCount: MatchesCount }) => this.onCount(side, e.matchesCount));
      bus.on("updatefindcontrolstate", (e: { state: number; matchesCount: MatchesCount }) => this.onCount(side, e.matchesCount, e.state));
    }
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getSnapshot = (): SearchSnapshot => this.snap;

  private set(patch: Partial<SearchSnapshot>): void {
    this.snap = { ...this.snap, ...patch };
    this.listeners.forEach((fn) => fn());
  }

  private onCount(side: SearchPane, count: MatchesCount, state?: number): void {
    if (side !== this.snap.pane || !this.snap.query) return;
    // updatefindmatchescount carries no state: a total of 0 while counting does not mean nothing was found, only NOT_FOUND settles it
    const status = state === FIND_PENDING ? "pending" : count.total > 0 ? "found" : state === FIND_NOT_FOUND ? "empty" : this.snap.status;
    this.set({ current: count.current, total: count.total, status, active: this.activeIndex(this.snap.results) });
    if (count.total !== this.snap.results.length) this.scheduleResults();
    if (state !== undefined) this.stepToTarget();
  }

  /** Index in `results` of the match pdf.js has selected. */
  private activeIndex(results: readonly SearchResult[]): number {
    const { pageIdx, matchIdx } = this.panes[this.snap.pane].findController.selected ?? NONE_SELECTED;
    if (pageIdx < 0 || matchIdx < 0) return -1;
    return results.findIndex((r) => r.page === pageIdx + 1 && r.index === matchIdx);
  }

  private pageText(doc: PDFDocumentProxy, pageIdx: number): Promise<string> {
    let pages = this.texts.get(doc);
    if (!pages) this.texts.set(doc, (pages = new Map()));
    let text = pages.get(pageIdx);
    if (!text) {
      text = readPageText(doc, pageIdx).catch(() => "");
      pages.set(pageIdx, text);
    }
    return text;
  }

  /** Rebuild the result list from the matches pdf.js has computed; calls arriving during a build trigger one more build at the end. */
  private scheduleResults(): void {
    if (this.building) {
      this.rebuildAgain = true;
      return;
    }
    this.building = true;
    void this.buildResults().finally(() => {
      this.building = false;
      if (this.rebuildAgain) {
        this.rebuildAgain = false;
        this.scheduleResults();
      }
    });
  }

  private async buildResults(): Promise<void> {
    const token = ++this.build;
    const { query, pane } = this.snap;
    const target = this.panes[pane];
    const doc = target.doc;
    if (!doc || !query) return;
    const starts: readonly (readonly number[] | undefined)[] = target.findController.pageMatches ?? [];
    const lengths: readonly (readonly number[] | undefined)[] = target.findController.pageMatchesLength ?? [];
    const pages: number[] = [];
    starts.forEach((m, i) => {
      if (m?.length) pages.push(i);
    });
    const texts = await Promise.all(pages.map((i) => this.pageText(doc, i)));
    if (token !== this.build || this.snap.query !== query || this.snap.pane !== pane) return;
    const results = pages.flatMap((i, k) => pageResults(i + 1, texts[k], starts[i] ?? [], lengths[i] ?? []));
    this.set({ results, active: this.activeIndex(results) });
  }

  private dispatch(pane: SearchPane, type: "" | "again", query: string, findPrevious: boolean): void {
    const target = this.panes[pane];
    if (!target.doc) return;
    target.eventBus.dispatch("find", {
      source: target,
      type,
      query,
      caseSensitive: false,
      entireWord: false,
      highlightAll: true,
      findPrevious,
      matchDiacritics: pane === "right",
    });
  }

  /** Start a new search for `query` in `pane`; clear highlighting in the other pane. */
  find(query: string, pane: SearchPane): void {
    const other: SearchPane = pane === "left" ? "right" : "left";
    if (this.snap.pane !== pane || !query) this.panes[other].eventBus.dispatch("findbarclose", { source: this.panes[other] });
    if (!query.trim()) {
      this.clear();
      return;
    }
    this.target = null;
    this.build++;
    this.set({ ...IDLE, query, pane, status: "pending" });
    this.dispatch(pane, "", query, false);
  }

  next(): void {
    this.target = null;
    if (this.snap.query) this.dispatch(this.snap.pane, "again", this.snap.query, false);
  }

  prev(): void {
    this.target = null;
    if (this.snap.query) this.dispatch(this.snap.pane, "again", this.snap.query, true);
  }

  /**
   * Go to result `i` of the list. On the same page as the selected match, step to it; on another page, open that page and search again
   * from its start (pdf.js starts from the page being viewed), then step to the right index within the page when pdf.js reports a selection.
   */
  select(i: number): void {
    const r = this.snap.results[i];
    const { query, pane } = this.snap;
    const target = this.panes[pane];
    if (!r || !query || !target.doc) return;
    const { pageIdx, matchIdx } = target.findController.selected ?? NONE_SELECTED;
    if (pageIdx === r.page - 1 && matchIdx >= 0) {
      this.target = null;
      this.step(r.index - matchIdx);
      return;
    }
    this.target = r;
    target.viewer.currentPageNumber = r.page;
    this.dispatch(pane, "", query, false);
  }

  private step(delta: number): void {
    for (let k = 0; k < Math.abs(delta); k++) this.dispatch(this.snap.pane, "again", this.snap.query, delta < 0);
  }

  private stepToTarget(): void {
    const r = this.target;
    if (!r) return;
    const { pageIdx, matchIdx } = this.panes[this.snap.pane].findController.selected ?? NONE_SELECTED;
    if (pageIdx !== r.page - 1 || matchIdx < 0) return;
    this.target = null;
    this.step(r.index - matchIdx);
  }

  clear(): void {
    for (const side of ["left", "right"] as const) this.panes[side].eventBus.dispatch("findbarclose", { source: this.panes[side] });
    this.target = null;
    this.build++;
    this.set({ ...IDLE });
  }

  /** Switch the search pane and search again with the same query. */
  setPane(pane: SearchPane): void {
    const { query } = this.snap;
    this.set({ pane });
    if (query) this.find(query, pane);
  }
}
