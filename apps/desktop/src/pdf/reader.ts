import { Overlay } from "./overlay";
import { coverPages } from "./page-cover";
import { readingPage } from "./reading-page";
import { Search } from "./search";
import { createSyncScroll, getPosition, type SyncScroll, setPosition } from "./sync-scroll";
import { createPane, type PdfPane } from "./viewer";

export interface ReaderSnapshot {
  /** Current page in the left pane (1-based) and the left pane's page count; 0 when nothing is open. */
  page: number;
  pages: number;
  scale: number;
  syncOn: boolean;
  /** Incremented whenever the left or right pane changes document, so the UI reloads the outline. */
  docs: number;
}

const ZOOM_STEP = 1.1;

/** Slack (px) when deciding the left pane is scrolled to the end. */
const BOTTOM_SLACK_PX = 2;

/** Longest time the picture of the old pages stays when the new ones take long to draw. */
const COVER_MS = 3000;

/** Path part of a right-pane tag (`path#date`). */
const pathOf = (tag: string | null) => tag?.slice(0, tag.lastIndexOf("#")) ?? null;

/** Wait `n` frames (PDF.js layout settles after a document or scale change). */
const frames = (n: number) =>
  new Promise<void>((resolve) => {
    const step = (left: number) => (left <= 0 ? resolve() : requestAnimationFrame(() => step(left - 1)));
    step(n);
  });
const ZOOM_MIN = 0.25;
const ZOOM_MAX = 5;

/**
 * Two PDF.js panes with synchronized scrolling and one shared zoom level. The left pane is the original,
 * the right pane is the translation. All navigation and zoom actions of the UI go through here.
 */
export class Reader {
  readonly left: PdfPane;
  readonly right: PdfPane;
  readonly sync: SyncScroll;
  readonly search: Search;
  /** Cross-highlight and highlight layer, click and selection events (left pane is the original, right pane is the translation). */
  readonly overlay: Overlay;
  /** Tag of the document open in the right pane (set by the caller), to know whether the right pane already shows the new translation. */
  rightTag: string | null = null;
  /** Path of the document open in the right pane, taken from its tag. */
  private rightPath: string | null = null;
  private zoomValue = "page-width";
  private docs = 0;
  private listeners = new Set<() => void>();
  /** PDF.js does not tolerate two overlapping loads on the same pane: every open runs sequentially. */
  private chain: Promise<unknown> = Promise.resolve();
  private snap: ReaderSnapshot = { page: 0, pages: 0, scale: 1, syncOn: true, docs: 0 };

  constructor(leftEl: HTMLDivElement, rightEl: HTMLDivElement) {
    this.left = createPane(leftEl);
    this.right = createPane(rightEl);
    this.sync = createSyncScroll(this.left, this.right);
    this.search = new Search({ left: this.left, right: this.right });
    this.overlay = new Overlay({ src: this.left, dst: this.right }, this.sync);
    this.left.eventBus.on("pagechanging", () => this.refresh());
    this.left.eventBus.on("scalechanging", () => this.refresh());
    this.left.eventBus.on("pagesinit", () => this.refresh());
    // Reaching the end of the last pages does not change PDF.js's current page, so also watch the scroll position (refresh only notifies on a change).
    leftEl.addEventListener("scroll", () => this.refresh(true), { passive: true });
  }

  private refresh(onlyIfPageChanged = false): void {
    const v = this.left.viewer;
    const el = this.left.container;
    const atEnd = el.scrollHeight > el.clientHeight && el.scrollTop + el.clientHeight >= el.scrollHeight - BOTTOM_SLACK_PX;
    const page = v.pagesCount ? readingPage(v.currentPageNumber, v.pagesCount, atEnd) : 0;
    if (onlyIfPageChanged && page === this.snap.page) return;
    this.snap = { page, pages: v.pagesCount, scale: v.currentScale, syncOn: this.sync.enabled, docs: this.docs };
    this.listeners.forEach((fn) => fn());
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getSnapshot = (): ReaderSnapshot => this.snap;

  private enqueue<T>(job: () => Promise<T>): Promise<T> {
    const run = this.chain.then(job, job);
    this.chain = run.catch(() => undefined);
    return run;
  }

  /** Open a PDF in the left pane, or close the pane when `bytes` is null. */
  openLeft(bytes: Uint8Array | null, page?: number | null): Promise<void> {
    return this.enqueue(async () => {
      if (bytes) await this.left.load(bytes, this.zoomValue);
      else await this.left.close();
      if (bytes && page && page <= this.left.viewer.pagesCount) this.left.viewer.currentPageNumber = page;
      this.alignIfBoth();
      this.docs++;
      this.refresh();
    });
  }

  /** `tag` is a newer version of the document already open in the right pane (a rebuild or a retranslation writes over the same file). */
  isNewVersion(tag: string | null): boolean {
    return this.right.doc !== null && this.rightPath !== null && this.rightPath === pathOf(tag);
  }

  /** Open the translation in the right pane, or close the right pane when `bytes` is null. `tag` labels the newly opened document. */
  openRight(bytes: Uint8Array | null, tag: string | null = null): Promise<void> {
    return this.enqueue(async () => {
      this.rightTag = null;
      // Closing and reopening the right pane (retranslate, rebuild) scrolls it back to the top, and PDF.js keeps the old scale even though
      // the value is still "page-width". While loading, scroll sync is off so the left pane is not dragged along; the scale is reapplied once
      // the layout has settled, the left pane keeps the reading position, the right pane aligns to it, and only then is sync turned back on.
      const keep = this.left.doc ? getPosition(this.left) : null;
      const syncOn = this.sync.enabled;
      const newVersion = this.isNewVersion(tag);
      this.rightPath = null;
      let uncover: (() => void) | null = null;
      this.sync.enabled = false;
      try {
        if (bytes) {
          if (newVersion) {
            await this.right.replace(bytes, this.zoomValue, () => {
              uncover = coverPages(this.right.container);
            });
          } else await this.right.load(bytes, this.zoomValue);
          await frames(2);
          // both panes at the same zoom level (the left pane may still have a scale computed from the old width, e.g. before the sidebar opened)
          for (const pane of [this.left, this.right]) if (pane.doc) pane.viewer.currentScaleValue = this.zoomValue;
          await frames(1);
        } else await this.right.close();
        if (keep && this.left.doc) setPosition(this.left, keep);
        this.alignIfBoth();
        await frames(1); // scroll events caused by the load arrive while sync is still off
      } finally {
        this.sync.enabled = syncOn;
        const remove = uncover as (() => void) | null;
        if (remove) void this.right.drawn(COVER_MS).then(remove);
      }
      this.rightTag = bytes ? tag : null;
      this.rightPath = bytes ? pathOf(tag) : null;
      this.alignIfBoth();
      this.docs++;
      this.refresh();
    });
  }

  private alignIfBoth(): void {
    if (this.left.doc && this.right.doc) this.sync.align(this.left, this.right);
  }

  /** `value` is a PDF.js value: "page-width", "page-fit" or a numeric scale. Applied to both panes. */
  setZoom(value: string): void {
    this.zoomValue = value;
    for (const pane of [this.left, this.right]) if (pane.doc) pane.viewer.currentScaleValue = value;
    this.alignIfBoth();
    this.refresh();
  }

  /**
   * The pane width changed (dragging the divider, opening or collapsing the right pane): reapply a "page-width" or "page-fit" scale to both
   * panes without changing the chosen zoom mode. A numeric zoom (the user zoomed in or out) is left unchanged.
   */
  relayout(): Promise<void> {
    return this.enqueue(async () => {
      if (this.zoomValue !== "page-width" && this.zoomValue !== "page-fit") return;
      for (const pane of [this.left, this.right]) if (pane.doc) pane.viewer.currentScaleValue = this.zoomValue;
      await frames(1);
      this.alignIfBoth();
      this.refresh();
    });
  }

  zoomBy(direction: 1 | -1): void {
    const next = Math.min(Math.max(this.left.viewer.currentScale * (direction > 0 ? ZOOM_STEP : 1 / ZOOM_STEP), ZOOM_MIN), ZOOM_MAX);
    this.setZoom(String(next));
  }

  /** Jump to page `page` (1-based) in both panes, even while scroll sync is off. */
  goToPage(page: number): void {
    for (const pane of [this.left, this.right]) {
      if (pane.doc) pane.viewer.currentPageNumber = Math.min(Math.max(Math.round(page), 1), pane.viewer.pagesCount);
    }
    this.refresh();
  }

  setSync(on: boolean): void {
    this.sync.setEnabled(on);
    this.refresh();
  }

  destroy(): void {
    this.overlay.destroy();
    this.sync.destroy();
  }
}
