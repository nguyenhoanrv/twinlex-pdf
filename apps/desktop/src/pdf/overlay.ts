// Highlight layer above the PDF.js text layer (paragraph cross-highlighting, highlights) and the click/selection events on both panes.
//
// - The layer is a `pt-layer` div inside each page's div, with `pointer-events: none` so it does not block text selection or link clicks.
//   Boxes are drawn in percentages of the page, so they scale with zoom on their own. PDF.js removes every foreign layer when it
//   re-renders a page (`PDFPageView.reset`, e.g. on zoom change), so the layer is redrawn on every `pagerendered`/`textlayerrendered` event.
// - Every box of the paragraph map is converted to the display frame according to the page rotation (`rotateBox`).
import type { Side } from "../translate/assist";
import type { Box, Highlight, ParagraphRecord } from "../translate/sidecar";
import { drawPreviews, type EditPreview, previewText } from "./edit-preview";
import { has, type PageSet } from "./page-set";
import {
  mergeRects,
  normalizeRotation,
  otherSide,
  type ParagraphMap,
  paragraphText,
  type Rotation,
  rotateBox,
  type SelectionPart,
} from "./parmap";
import { matchingRange } from "./sentence-match";
import type { SyncScroll } from "./sync-scroll";
import { cleanText, findAll, locateOffset, occurrenceRects, type PageText, spansFromTextContent, spansIn } from "./text-locate";
import type { PdfPane } from "./viewer";

/** The part of a selection on one page, with that part's text. */
export interface SelectionPartText extends SelectionPart {
  text: string;
}

/** A selection just completed on one pane (mouse released). */
export interface PaneSelection {
  /** Side of the selection; null when there is no translation (the overlay is off). */
  side: Side | null;
  /** Selected text (whitespace collapsed). */
  text: string;
  parts: SelectionPartText[];
  /** Paragraph holding most of the selection; null when there is no map or the selection touches no paragraph. */
  paragraph: ParagraphRecord | null;
  /** Box of the selection on screen (px, in the window viewport), to place the toolbar and the Explain card. */
  anchor: { top: number; bottom: number; left: number; right: number };
  /** `click`: a paragraph clicked without dragging (the whole paragraph); `drag`: text selected by hand. */
  origin: "click" | "drag";
  /** The highlight under the click. */
  highlightId?: string;
}

/**
 * A click (not a drag) on a paragraph or a highlight: that paragraph has just been highlighted on both sides. The selection listeners
 * then receive the whole paragraph as a selection with origin `click` (`readSelection`). `id` is empty for a highlight that belongs
 * to no paragraph.
 */
export interface ParagraphClick {
  id: string;
  side: Side;
  /** Click point on screen (px, in the window viewport), to place the "Sửa" (Edit) button. */
  x: number;
  y: number;
  /** The click point lies on this highlight (a highlight of that same side). */
  highlightId?: string;
}

/**
 * Marker on a paragraph on the translated side: edited is a hand-edited paragraph whose PDF has not been rebuilt yet (dashed underline),
 * rejected is an edit refused by the core's guard (wavy underline in the danger color, with a clickable "Bị từ chối" (Rejected) label).
 */
export type ParagraphMark = "edited" | "rejected";

/** Click on a paragraph's "Bị từ chối" (Rejected) label: `anchor` is the label's box on screen (px, in the window viewport). */
export interface RejectedClick {
  id: string;
  anchor: { top: number; bottom: number; left: number; right: number };
}

/** split: original and translation, with cross-highlighting; off: no translation yet, do nothing. */
export type OverlayMode = "split" | "off";

/** "Not translated" banner at the top of each untranslated page of a partial translation (translation pane). */
export interface UntranslatedBanner {
  /** Name of the chapter containing the page; null when the book has no outline (the banner reads "Trang này chưa dịch"). */
  titleOf(page: number): string | null;
  /** The page is already in a pending or running additional translation run: the banner reads "Đang chờ dịch". */
  queued(page: number): boolean;
  /** Click on the banner's button: open the Translate dialog with this chapter (or page) preselected. */
  onTranslate(page: number): void;
}

/** PDF.js: `RenderingStates.FINISHED`. */
const RENDER_FINISHED = 3;

interface Active {
  id: string;
  /** Sides that get highlighted. Clicking a paragraph: both; selecting text: only the other side (this side already has the selection). */
  sides: Side[];
  /** The selected text behind it: the other side then lights only the matching sentences. */
  picked?: PickedText;
}

/** Text picked on one side of a paragraph (a saved highlight, or the current selection). */
interface PickedText {
  side: Side;
  page: number;
  text: string;
  rects: Box[];
  /** Position in the paragraph's text; -1 when it is not there; missing when not looked up yet. */
  offset?: number;
}

/** What was read from an open document to place sentences. Belongs to that document: a rebuilt PDF starts empty. */
interface SentenceLayout {
  /** Page text by page number; undefined while it is being read, null when it cannot be read. */
  pages: Map<number, PageText | null | undefined>;
  /** Boxes on this document that match a text picked on the other side; null: the whole paragraph. */
  boxes: WeakMap<PickedText, Box[] | null>;
}

const CLICK_SLOP_PX = 4;
const FLASH_MS = 1600;
/** The pointer lights a paragraph again this long after the last scroll. */
const HOVER_AFTER_SCROLL_MS = 150;
/** Programmatic scrolling fires scroll events; within this window they do not count as user scrolling (the toolbar is not hidden). */
const PROGRAMMATIC_SCROLL_MS = 400;

const percent = (v: number) => `${(v * 100).toFixed(3)}%`;

/** Page text (PDF.js text content) per open document; dropped when the document changes. */
type TextCache = WeakMap<object, Map<number, Promise<PageText | null>>>;

let measure: CanvasRenderingContext2D | null | undefined;

/** Width of `text` in a plain font: closer to where the characters of a line really are than counting them. */
function textWidth(text: string): number {
  if (measure === undefined) {
    measure = document.createElement("canvas").getContext("2d");
    if (measure) measure.font = "16px sans-serif";
  }
  return measure ? measure.measureText(text).width : text.length;
}

export class Overlay {
  private map: ParagraphMap | null = null;
  private mode: OverlayMode = "off";
  private highlights: Highlight[] = [];
  /** Highlights by the page they show on, per side; null after the list or the map changed, until the next draw. */
  private highlightPages: Record<Side, Map<number, Highlight[]>> | null = null;
  /** While positive, changes to the translation pane wait: it still shows the previous version of the PDF (see `holdTranslation`). */
  private holds = 0;
  private marks = new Map<string, ParagraphMark>();
  /** Paragraph id → its raw text not in the PDF yet. */
  private previews: ReadonlyMap<string, string> = new Map();
  private previewed = new Set<number>();
  private active: Active | null = null;
  private flashId: string | null = null;
  /** Paragraph just jumped to (outline, Chat, review list): flashes once on both sides. */
  private flashParagraphId: string | null = null;
  private pageFlash = new Map<HTMLElement, ReturnType<typeof setTimeout>>();
  private rejectedListeners = new Set<(c: RejectedClick) => void>();
  private flashTimer: ReturnType<typeof setTimeout> | undefined;
  private drawn = new Map<PdfPane, Set<number>>();
  private down: { x: number; y: number } | null = null;
  /** Paragraph under the pointer, lit more faintly than the active one. */
  private hover: string | null = null;
  private hoverFrame = 0;
  private lastScroll = -Infinity;
  /** Paragraph the first-read hint points at. */
  private hint: string | null = null;
  /** Paragraph whose card is open: everything around it is dimmed, on both sides. */
  private spot: string | null = null;
  private linkListeners = new Set<() => void>();
  private lastProgrammatic = new Map<PdfPane, number>();
  private selectListeners = new Set<(s: PaneSelection | null) => void>();
  private dismissListeners = new Set<() => void>();
  private jumpListeners = new Set<(side: Side) => void>();
  private clickListeners = new Set<(c: ParagraphClick | null) => void>();
  /** The paragraph the last click landed on, as a selection: `readSelection` hands it on when the window selection is empty. */
  private clickedParagraph: PaneSelection | null = null;
  private textCache: TextCache = new WeakMap();
  private sentenceLayouts = new WeakMap<object, SentenceLayout>();
  private cleanup: (() => void)[] = [];
  private translated: PageSet | null = null;
  private banner: UntranslatedBanner | null = null;
  private bannered = new Set<number>();

  constructor(
    private readonly panes: Record<Side, PdfPane>,
    private readonly sync: SyncScroll,
  ) {
    for (const side of ["src", "dst"] as const) {
      const pane = panes[side];
      this.drawn.set(pane, new Set());
      const redraw = ({ pageNumber }: { pageNumber: number }) => this.drawPage(side, pageNumber);
      pane.eventBus.on("pagerendered", redraw);
      pane.eventBus.on("textlayerrendered", redraw);
      pane.eventBus.on("pagesinit", () => {
        this.drawn.get(pane)!.clear();
        this.redrawAll();
      });
      const el = pane.container;
      const onDown = (e: PointerEvent) => {
        this.down = e.button === 0 ? { x: e.clientX, y: e.clientY } : null;
      };
      const onClick = (e: MouseEvent) => this.onClick(side, e);
      const onMove = (e: PointerEvent) => this.trackPointer(side, e);
      const onLeave = () => {
        cancelAnimationFrame(this.hoverFrame);
        this.setHover(null);
      };
      const onScroll = () => {
        this.lastScroll = performance.now();
        this.setHover(null);
        if (performance.now() - (this.lastProgrammatic.get(pane) ?? -Infinity) < PROGRAMMATIC_SCROLL_MS) return;
        this.dismissListeners.forEach((fn) => fn());
      };
      el.addEventListener("pointerdown", onDown);
      el.addEventListener("click", onClick);
      el.addEventListener("scroll", onScroll, { passive: true });
      el.addEventListener("pointermove", onMove);
      el.addEventListener("pointerleave", onLeave);
      this.cleanup.push(() => {
        el.removeEventListener("pointermove", onMove);
        el.removeEventListener("pointerleave", onLeave);
        el.removeEventListener("pointerdown", onDown);
        el.removeEventListener("click", onClick);
        el.removeEventListener("scroll", onScroll);
      });
    }
    const onUp = (e: PointerEvent) => {
      // a click inside the toolbar or the Explain card is not a new text selection
      if (e.button !== 0 || (e.target as Element | null)?.closest?.(".pt-ui")) return;
      // wait for the browser to settle the selection (double/triple click selects a word/line after pointerup)
      requestAnimationFrame(() => this.readSelection());
    };
    document.addEventListener("pointerup", onUp);
    this.cleanup.push(() => document.removeEventListener("pointerup", onUp));
  }

  destroy(): void {
    this.cleanup.forEach((fn) => fn());
    clearTimeout(this.flashTimer);
    cancelAnimationFrame(this.hoverFrame);
    this.pageFlash.forEach((timer) => clearTimeout(timer));
  }

  /** Click on a "Bị từ chối" (Rejected) label on a paragraph of the translation pane: the UI opens the reason card. */
  onRejectedClick(fn: (c: RejectedClick) => void): () => void {
    this.rejectedListeners.add(fn);
    return () => this.rejectedListeners.delete(fn);
  }

  /** Receive a new selection (null when the selection is dropped or empty). */
  onSelect(fn: (s: PaneSelection | null) => void): () => void {
    this.selectListeners.add(fn);
    return () => this.selectListeners.delete(fn);
  }

  /** The paragraph linked across the two panes changed (pointer, click, selection), see `linked`. */
  onLinkChange(fn: () => void): () => void {
    this.linkListeners.add(fn);
    return () => this.linkListeners.delete(fn);
  }

  /** Paragraph to connect between the panes: the one under the pointer, else the active one. */
  linked(): string | null {
    return this.mode === "split" ? (this.hover ?? this.active?.id ?? null) : null;
  }

  private linkChanged(): void {
    this.linkListeners.forEach((fn) => fn());
  }

  /** Box of paragraph `id` on side `side` on screen (px, window viewport); null when its page is not there. */
  screenBox(id: string, side: Side): { top: number; bottom: number; left: number; right: number } | null {
    const para = this.map?.byId(id);
    const pane = this.panes[side];
    const view = para && pane.doc ? pane.viewer.getPageView(para.page - 1) : null;
    const div = view?.div as HTMLElement | undefined;
    if (!para || !div) return null;
    const rotation = normalizeRotation(view?.viewport?.rotation ?? 0);
    const boxes = this.map!.boxes(para, side).map((b) => rotateBox(b, rotation));
    return boxes.length ? boxesOnScreen(boxes, div) : null;
  }

  /** The whole paragraph `id` on side `side` as a clicked selection; null when its page is not there. */
  paragraphAt(id: string, side: Side): PaneSelection | null {
    const para = this.map?.byId(id);
    const pane = this.panes[side];
    const view = para && pane.doc ? pane.viewer.getPageView(para.page - 1) : null;
    const div = view?.div as HTMLElement | undefined;
    if (!para || !div) return null;
    return this.paragraphSelection(side, para, div, para.page, normalizeRotation(view?.viewport?.rotation ?? 0));
  }

  /** Outlines the paragraph the first-read hint talks about (translation side). */
  setHint(id: string | null): void {
    if (id === this.hint) return;
    this.hint = id;
    this.redrawAll();
  }

  private trackPointer(side: Side, e: PointerEvent): void {
    if (this.mode !== "split" || !this.map) return;
    const { clientX, clientY, buttons, target } = e;
    cancelAnimationFrame(this.hoverFrame);
    this.hoverFrame = requestAnimationFrame(() => {
      // not while a selection is being dragged, nor while the page moves under a still pointer
      if (buttons !== 0 || performance.now() - this.lastScroll < HOVER_AFTER_SCROLL_MS) return this.setHover(null);
      const pageDiv = (target as Element | null)?.closest?.<HTMLElement>(".page");
      const page = Number(pageDiv?.dataset.pageNumber);
      if (!pageDiv || !page || !this.map) return this.setHover(null);
      const rotation = normalizeRotation(this.panes[side].viewer.getPageView(page - 1)?.viewport?.rotation ?? 0);
      const [x, y] = this.pointOnPage(pageDiv, clientX, clientY);
      this.setHover(this.map.hitTest(side, page, x, y, rotation)?.id ?? null);
    });
  }

  /** Redraws only the pages of the two paragraphs involved: this runs as the pointer moves. */
  private setHover(id: string | null): void {
    if (id === this.hover) return;
    const pages = new Set([this.map?.byId(this.hover)?.page, this.map?.byId(id)?.page]);
    this.hover = id;
    for (const page of pages) {
      if (page === undefined) continue;
      for (const side of ["src", "dst"] as const) {
        if (side === "dst" && this.holds > 0) continue;
        this.drawPage(side, page);
      }
    }
    this.linkChanged();
  }

  /** Click on a paragraph (the paragraph gets highlighted) or outside any paragraph (null). */
  onParagraphClick(fn: (c: ParagraphClick | null) => void): () => void {
    this.clickListeners.add(fn);
    return () => this.clickListeners.delete(fn);
  }

  /** The user scrolls a pane: the selection toolbar should hide. */
  onDismiss(fn: () => void): () => void {
    this.dismissListeners.add(fn);
    return () => this.dismissListeners.delete(fn);
  }

  /** The program brings a side to one of that side's highlights (notes list): a narrow layout showing only one side switches to this side. */
  onJump(fn: (side: Side) => void): () => void {
    this.jumpListeners.add(fn);
    return () => this.jumpListeners.delete(fn);
  }

  setMode(mode: OverlayMode): void {
    if (mode === this.mode) return;
    this.mode = mode;
    if (mode !== "split") this.active = this.hover = null;
    this.redrawAll();
    this.linkChanged();
  }

  getMode(): OverlayMode {
    return this.mode;
  }

  /**
   * Translated pages of the open translation; `null` (the whole book, or no translation yet) draws no banner. Pages outside this set in the
   * translation pane show the original page with a "not translated" banner. This set belongs to the open translation: the caller resets it
   * when the document changes or the translation is reloaded.
   */
  setTranslatedPages(pages: PageSet | null, banner: UntranslatedBanner | null = null): void {
    this.translated = pages;
    this.banner = banner;
    this.redrawAll();
  }

  setMap(map: ParagraphMap | null): void {
    this.map = map;
    this.sentenceLayouts = new WeakMap();
    this.highlightPages = null;
    this.active = this.hover = null;
    this.redrawAll();
    this.linkChanged();
  }

  getMap(): ParagraphMap | null {
    return this.map;
  }

  setHighlights(list: Highlight[]): void {
    this.highlights = list;
    this.highlightPages = null;
    this.redrawAll();
  }

  /** Small markers at the corner of paragraphs on the translated side (paragraph id → marker kind). */
  setMarks(marks: ReadonlyMap<string, ParagraphMark>): void {
    const same = marks.size === this.marks.size && [...marks].every(([id, m]) => this.marks.get(id) === m);
    if (same) return;
    this.marks = new Map(marks);
    this.redrawAll();
  }

  /** Show new text over paragraphs of the translated side whose PDF has not been rebuilt yet (paragraph id → raw text of the edit). */
  setPreviews(previews: ReadonlyMap<string, string>): void {
    const same = previews.size === this.previews.size && [...previews].every(([id, t]) => this.previews.get(id) === t);
    if (same) return;
    this.previews = previews;
    this.redrawAll();
  }

  /** Dim both panes around paragraph `id` (the open paragraph card); null turns it off. */
  spotlight(id: string | null): void {
    if (this.spot === id) return;
    this.spot = id;
    this.redrawAll();
  }

  /** Turn off cross-highlighting (Esc, click outside). */
  clearActive(): void {
    if (!this.active) return;
    this.active = null;
    this.redrawAll();
    this.linkChanged();
  }

  /**
   * Highlight paragraph `id` on sides `sides`, and scroll the sides in `scroll` so the paragraph comes into view if it is off screen.
   * With `picked` (text selected on one side) the other side lights only the matching sentences.
   */
  activate(id: string, sides: Side[], scroll: Side[] = [], picked?: PickedText): boolean {
    if (this.mode !== "split" || !this.map?.byId(id)) return false;
    this.active = { id, sides, picked };
    this.redrawAll();
    this.linkChanged();
    for (const side of scroll) {
      const place = this.map.place(id, side);
      if (place) this.reveal(side, place.page, place.boxes, true);
    }
    return true;
  }

  /** Jump to a highlight (Notes tab) and flash it for a few seconds. Returns false if its pane is not open. */
  revealHighlight(h: Highlight): boolean {
    const pane = this.mode === "split" ? this.panes[h.side] : this.panes.src;
    if (!pane.doc) return false;
    this.jumpListeners.forEach((fn) => fn(this.mode === "split" ? h.side : "src"));
    const rects = h.rects.length ? h.rects : null;
    if (this.mode === "split") {
      if (rects) this.reveal(h.side, h.page, rects, false);
      else {
        const place = this.map?.place(h.paragraph_id, h.side);
        if (place) this.reveal(h.side, place.page, place.boxes, true);
        else this.goToPage(pane, h.page);
      }
      // the other side follows to the matching paragraph if there is a map
      const other = this.map?.place(h.paragraph_id, otherSide(h.side));
      if (other) this.reveal(otherSide(h.side), other.page, other.boxes, true);
    } else this.goToPage(pane, h.page);
    this.flash(h.id);
    return true;
  }

  /** Jump to a paragraph (generated outline, citation card in Chat, review list), highlight it on both sides and flash it once. */
  revealParagraph(id: string): boolean {
    if (this.mode !== "split" || !this.activate(id, ["src", "dst"], ["src", "dst"])) return false;
    this.flash(null, id);
    return true;
  }

  /** Flash page `page` once in the open panes (jumping to an outline entry with no specific paragraph). */
  flashPage(page: number): void {
    for (const pane of [this.panes.src, this.panes.dst]) {
      const div = pane.doc ? (pane.viewer.getPageView(page - 1)?.div as HTMLElement | undefined) : undefined;
      if (!div) continue;
      clearTimeout(this.pageFlash.get(div));
      div.classList.remove("pt-page-flash");
      // read layout so the browser restarts the animation when the same page is flashed twice in a row
      void div.offsetWidth;
      div.classList.add("pt-page-flash");
      this.pageFlash.set(
        div,
        setTimeout(() => {
          div.classList.remove("pt-page-flash");
          this.pageFlash.delete(div);
        }, FLASH_MS),
      );
    }
  }

  private flash(highlightId: string | null, paragraphId: string | null = null): void {
    clearTimeout(this.flashTimer);
    this.flashId = highlightId;
    this.flashParagraphId = paragraphId;
    this.redrawAll();
    this.flashTimer = setTimeout(() => {
      this.flashId = null;
      this.flashParagraphId = null;
      this.redrawAll();
    }, FLASH_MS);
  }

  private goToPage(pane: PdfPane, page: number): void {
    if (pane.doc) pane.viewer.currentPageNumber = Math.min(Math.max(page, 1), pane.viewer.pagesCount);
  }

  /**
   * Bring boxes `boxes` of page `page` into view if they are not fully visible. `mapFrame`: the boxes are in the map's frame
   * (unrotated) and need converting; otherwise they are display-frame boxes.
   */
  private reveal(side: Side, page: number, boxes: Box[], mapFrame: boolean): void {
    const pane = this.panes[side];
    const view = pane.doc ? pane.viewer.getPageView(page - 1) : null;
    if (!view?.div || !boxes.length) return;
    const rotation = normalizeRotation(view.viewport?.rotation ?? 0);
    const shown = mapFrame ? boxes.map((b) => rotateBox(b, rotation)) : boxes;
    const y0 = Math.min(...shown.map((b) => b[1]));
    const y1 = Math.max(...shown.map((b) => b[3]));
    const div = view.div;
    const base = div.offsetTop + div.clientTop;
    const top = base + y0 * div.clientHeight;
    const bottom = base + y1 * div.clientHeight;
    const c = pane.container;
    if (top >= c.scrollTop && bottom <= c.scrollTop + c.clientHeight) return;
    this.lastProgrammatic.set(pane, performance.now());
    this.sync.scrollPane(pane, top - c.clientHeight * 0.25);
  }

  private sideOf(pane: PdfPane): Side {
    return pane === this.panes.src ? "src" : "dst";
  }

  /**
   * The translation pane is about to open a newer version of the PDF it shows. Until the returned function is called its pages keep what is
   * drawn on them now: the text of an edit must not disappear before the page that contains it is there.
   */
  holdTranslation(): () => void {
    this.holds++;
    let held = true;
    return () => {
      if (!held) return;
      held = false;
      this.holds--;
      this.redrawAll();
    };
  }

  /** Redraws the pages that have pixels, plus the ones that still carry something of ours. Every other page is drawn by `pagerendered`: a
   *  book has highlights on hundreds of pages, and only a handful of them are rendered at any time. */
  private redrawAll(): void {
    const dim = this.mode === "split" && !!this.spot && !!this.map?.byId(this.spot);
    for (const side of ["src", "dst"] as const) this.panes[side].container.classList.toggle("pt-dim", dim);
    for (const side of ["src", "dst"] as const) {
      if (side === "dst" && this.holds > 0) continue;
      const pane = this.panes[side];
      const pages = new Set(this.drawn.get(pane)!);
      if (side === "dst") for (const p of [...this.previewed, ...this.bannered]) pages.add(p);
      const count = pane.doc ? pane.viewer.pagesCount : 0;
      for (let p = 1; p <= count; p++) if (pane.viewer.getPageView(p - 1)?.renderingState === RENDER_FINISHED) pages.add(p);
      for (const p of pages) this.drawPage(side, p);
    }
  }

  /** Draw, update or remove the text of edits on page `page` of the translation pane. */
  private syncPreviews(page: number): void {
    const pane = this.panes.dst;
    const view = pane.doc ? pane.viewer.getPageView(page - 1) : null;
    const div = view?.div as HTMLDivElement | undefined;
    // a page without pixels has nothing to cover and no colours to take; `pagerendered` brings us back
    if (!div || view?.renderingState !== RENDER_FINISHED) return;
    const rotation = normalizeRotation(view.viewport?.rotation ?? 0);
    const list: EditPreview[] = [];
    if (this.mode === "split" && this.map)
      for (const [id, next] of this.previews) {
        const p = this.map.byId(id);
        const box = p?.page === page ? this.map.boxes(p, "dst")[0] : undefined;
        if (p && box)
          list.push({
            box: rotateBox(box, rotation),
            text: previewText(next, p),
            current: cleanText(p.dst_text),
            bold: p.layout_label === "title",
          });
      }
    drawPreviews(div, list);
    if (list.length) this.previewed.add(page);
    else this.previewed.delete(page);
  }

  private wantsBanner(): boolean {
    return this.mode === "split" && this.translated !== null && this.banner !== null;
  }

  /** Draw, update or remove the "not translated" banner of page `page` in the translation pane. */
  private syncBanner(page: number): void {
    const pane = this.panes.dst;
    const div = (pane.doc ? pane.viewer.getPageView(page - 1)?.div : null) as HTMLDivElement | null | undefined;
    if (!div) {
      this.bannered.delete(page);
      return;
    }
    const existing = div.querySelector<HTMLDivElement>(":scope > .pt-banner");
    const banner = this.banner;
    if (!banner || !this.wantsBanner() || has(this.translated as PageSet, page)) {
      existing?.remove();
      this.bannered.delete(page);
      return;
    }
    // Mid-page card in the style of shadcn's `empty`, built with DOM because it lives inside a PDF.js page (outside React); styles in pdf-layer.css.
    const el = existing ?? document.createElement("div");
    el.className = "pt-banner pt-ui";
    const title = banner.titleOf(page);
    const queued = banner.queued(page);
    const card = document.createElement("div");
    card.className = "pt-banner-card";
    card.setAttribute("role", "note");
    const heading = document.createElement("p");
    heading.className = "pt-banner-title";
    heading.textContent = title ?? `Trang ${page}`;
    const text = document.createElement("p");
    text.className = "pt-banner-text";
    text.textContent = title ? "Chương này chưa dịch" : "Trang này chưa dịch";
    let action: HTMLElement;
    if (queued) {
      action = document.createElement("p");
      action.className = "pt-banner-status";
      action.textContent = "Đang chờ dịch";
    } else {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = title ? "Dịch chương này" : "Dịch trang này";
      button.addEventListener("click", (e) => {
        e.stopPropagation();
        banner.onTranslate(page);
      });
      action = button;
    }
    card.replaceChildren(heading, text, action);
    el.replaceChildren(card);
    if (div.lastElementChild !== el) div.append(el);
    this.bannered.add(page);
  }

  /** Highlights to draw on page `page` of side `side`: its own, and those of the other side whose paragraph is on this page. */
  private highlightsOn(side: Side, page: number): readonly Highlight[] {
    if (!this.highlightPages) {
      const pages = { src: new Map<number, Highlight[]>(), dst: new Map<number, Highlight[]>() };
      const add = (s: Side, p: number | undefined, h: Highlight) => {
        if (p === undefined) return;
        const list = pages[s].get(p);
        if (list) list.push(h);
        else pages[s].set(p, [h]);
      };
      for (const h of this.highlights) {
        add(h.side, h.page, h);
        add(otherSide(h.side), this.map?.byId(h.paragraph_id)?.page, h);
      }
      this.highlightPages = pages;
    }
    return this.highlightPages[side].get(page) ?? [];
  }

  private sentenceLayout(doc: object): SentenceLayout {
    let layout = this.sentenceLayouts.get(doc);
    if (!layout) this.sentenceLayouts.set(doc, (layout = { pages: new Map(), boxes: new WeakMap() }));
    return layout;
  }

  /** Text of a page if it has been read; otherwise undefined, and the page is redrawn on both sides once it is there. */
  private readPageText(side: Side, page: number): PageText | null | undefined {
    const doc = this.panes[side].doc;
    if (!doc) return null;
    const { pages } = this.sentenceLayout(doc);
    if (!pages.has(page)) {
      pages.set(page, undefined);
      void this.pageText(side, page).then((text) => {
        pages.set(page, text);
        // a paragraph and its translation are on the same page number
        for (const s of ["src", "dst"] as const) {
          const pane = this.panes[s];
          if (s === "dst" && this.holds > 0) continue;
          if (pane.doc && pane.viewer.getPageView(page - 1)?.renderingState === RENDER_FINISHED) this.drawPage(s, page);
        }
      });
    }
    return pages.get(page);
  }

  /**
   * Boxes on side `side` for a text picked on the other side of `para`, in the display frame: the matching sentences, or the whole paragraph
   * when they cannot be told apart. Empty while the page text is being read, so the whole paragraph does not flash first.
   */
  private counterpartBoxes(picked: PickedText, para: ParagraphRecord, side: Side, rotation: Rotation): Box[] {
    const doc = this.panes[side].doc;
    let boxes: Box[] | null | undefined = null;
    // the text of an unbuilt edit covers the paragraph: the sentences underneath are not what is shown
    if (doc && !(side === "dst" && this.previews.has(para.id))) {
      const cache = this.sentenceLayout(doc).boxes;
      boxes = cache.get(picked);
      if (boxes === undefined) {
        boxes = this.findSentences(picked, para, side, rotation);
        if (boxes !== undefined) cache.set(picked, boxes);
      }
      if (boxes === undefined) return [];
    }
    return boxes ?? this.map!.boxes(para, side).map((b) => rotateBox(b, rotation));
  }

  /** The search behind `counterpartBoxes`: null for the whole paragraph, undefined while page text is being read. */
  private findSentences(picked: PickedText, para: ParagraphRecord, side: Side, rotation: Rotation): Box[] | null | undefined {
    const own = paragraphText(para, picked.side);
    const other = paragraphText(para, side);
    const found = findAll(own, picked.text);
    let offset = picked.offset;
    if (offset === undefined) {
      // text that occurs several times in the paragraph: the page tells which one was selected
      const page = found.length > 1 ? this.readPageText(picked.side, picked.page) : null;
      if (page === undefined) return undefined;
      offset = locateOffset(own, picked.text, picked.rects, page, this.map!.boxes(para, picked.side));
    }
    const range = found.find((r) => r[0] === offset);
    const target = range && matchingRange(own, other, range);
    if (!target) return null;
    const page = this.readPageText(side, para.page);
    if (page === undefined) return undefined;
    if (!page || page.rotation !== rotation) return null;
    const text = other.slice(target[0], target[1]);
    const inText = findAll(other, text);
    const shown = this.map!.boxes(para, side).map((b) => rotateBox(b, rotation));
    const onPage = occurrenceRects(spansIn(page.spans, shown), text, textWidth);
    const rects = onPage.length === inText.length ? onPage[inText.findIndex((r) => r[0] === target[0])] : undefined;
    return rects?.length ? mergeRects(rects) : null;
  }

  /** Boxes to draw on page `page` of side `side`, in the display frame. */
  private boxesFor(side: Side, page: number, rotation: Rotation): { box: Box; cls: string; id?: string }[] {
    const out: { box: Box; cls: string; id?: string }[] = [];
    if (this.mode !== "split") return out;
    const map = this.map;
    for (const h of this.highlightsOn(side, page)) {
      const flash = h.id === this.flashId ? " pt-flash" : "";
      if (h.side === side && h.page === page) {
        const review = h.needs_review ? " pt-review" : "";
        for (const r of h.rects) out.push({ box: r, cls: `pt-hl pt-color-${h.color}${review}${flash}`, id: h.id });
      } else if (h.side !== side && map) {
        const p = map.byId(h.paragraph_id);
        if (p && p.page === page)
          for (const box of this.counterpartBoxes(h, p, side, rotation))
            out.push({ box, cls: `pt-hl-soft pt-color-${h.color}${flash}`, id: h.id });
      }
    }
    if (this.active?.sides.includes(side) && map) {
      const p = map.byId(this.active.id);
      const flash = this.flashParagraphId === this.active.id ? " pt-flash" : "";
      const { picked } = this.active;
      if (p && p.page === page) {
        const lit =
          picked && picked.side !== side
            ? this.counterpartBoxes(picked, p, side, rotation)
            : map.boxes(p, side).map((b) => rotateBox(b, rotation));
        for (const box of lit) out.push({ box, cls: `pt-active${flash}` });
      }
    }
    if (map && this.hover && !(this.active?.id === this.hover && this.active.sides.includes(side))) {
      const p = map.byId(this.hover);
      if (p && p.page === page) for (const b of map.boxes(p, side)) out.push({ box: rotateBox(b, rotation), cls: "pt-hover" });
    }
    if (side === "dst" && map && this.hint) {
      const p = map.byId(this.hint);
      if (p && p.page === page) for (const b of map.boxes(p, side)) out.push({ box: rotateBox(b, rotation), cls: "pt-hint" });
    }
    if (side === "dst" && map) {
      for (const [id, kind] of this.marks) {
        const p = map.byId(id);
        if (p && p.page === page) for (const b of map.boxes(p, side)) out.push({ box: rotateBox(b, rotation), cls: `pt-${kind}` });
      }
    }
    return out;
  }

  /** "Bị từ chối" (Rejected) labels at the top-left corner of rejected paragraphs on page `page` of the translation pane, in the display frame. */
  private flagsFor(page: number, rotation: Rotation): { id: string; box: Box }[] {
    const map = this.map;
    if (this.mode !== "split" || !map) return [];
    const out: { id: string; box: Box }[] = [];
    for (const [id, kind] of this.marks) {
      const p = map.byId(id);
      const first = kind === "rejected" && p && p.page === page ? map.boxes(p, "dst")[0] : undefined;
      if (first) out.push({ id, box: rotateBox(first, rotation) });
    }
    return out;
  }

  private drawPage(side: Side, page: number): void {
    const pane = this.panes[side];
    const drawn = this.drawn.get(pane)!;
    const view = pane.doc ? pane.viewer.getPageView(page - 1) : null;
    const div = view?.div as HTMLDivElement | undefined;
    if (side === "dst") {
      this.syncPreviews(page);
      this.syncBanner(page);
    }
    if (!div) {
      drawn.delete(page);
      return;
    }
    const rotation = normalizeRotation(view?.viewport?.rotation ?? 0);
    if (side === "dst") this.drawFlags(div, page, rotation);
    this.drawSpot(div, side, page, rotation);
    const boxes = this.boxesFor(side, page, rotation);
    let layer = div.querySelector<HTMLDivElement>(":scope > .pt-layer");
    if (!boxes.length) {
      layer?.remove();
      if (div.querySelector(":scope > .pt-spot")) drawn.add(page);
      else drawn.delete(page);
      return;
    }
    if (!layer) {
      layer = document.createElement("div");
      layer.className = "pt-layer";
      layer.setAttribute("aria-hidden", "true");
    }
    // always keep it last so it sits above the text layer (PDF.js may insert new layers after ours)
    if (div.lastElementChild !== layer) div.append(layer);
    layer.replaceChildren(
      ...boxes.map(({ box, cls, id }) => {
        const el = document.createElement("div");
        el.className = cls;
        if (id) el.dataset.highlight = id;
        el.style.left = percent(box[0]);
        el.style.top = percent(box[1]);
        el.style.width = percent(Math.max(box[2] - box[0], 0));
        el.style.height = percent(Math.max(box[3] - box[1], 0));
        return el;
      }),
    );
    drawn.add(page);
  }

  /** The clear window over the spotlit paragraph: one box around its parts on this page, its shadow dims the rest of the page. */
  private drawSpot(div: HTMLDivElement, side: Side, page: number, rotation: Rotation): void {
    let host = div.querySelector<HTMLDivElement>(":scope > .pt-spot");
    const p = this.mode === "split" && this.spot ? this.map?.byId(this.spot) : undefined;
    const parts = p && p.page === page ? this.map!.boxes(p, side).map((b) => rotateBox(b, rotation)) : [];
    if (!parts.length) {
      host?.remove();
      return;
    }
    if (!host) {
      host = document.createElement("div");
      host.className = "pt-spot";
      host.setAttribute("aria-hidden", "true");
      host.append(document.createElement("div"));
      div.append(host);
    }
    const [x0, y0] = [Math.min(...parts.map((b) => b[0])), Math.min(...parts.map((b) => b[1]))];
    const [x1, y1] = [Math.max(...parts.map((b) => b[2])), Math.max(...parts.map((b) => b[3]))];
    const window = host.firstElementChild as HTMLElement;
    window.style.left = percent(x0);
    window.style.top = percent(y0);
    window.style.width = percent(x1 - x0);
    window.style.height = percent(y1 - y0);
  }

  /**
   * "Bị từ chối" (Rejected) labels on a page of the translation pane: a separate layer (not `aria-hidden` like the highlight layer, because
   * the labels are clickable buttons), carrying `pt-ui` so clicking them is not treated as a text selection or a paragraph click.
   */
  private drawFlags(div: HTMLDivElement, page: number, rotation: Rotation): void {
    const flags = this.flagsFor(page, rotation);
    let host = div.querySelector<HTMLDivElement>(":scope > .pt-flags");
    if (!flags.length) {
      host?.remove();
      return;
    }
    if (!host) {
      host = document.createElement("div");
      host.className = "pt-flags pt-ui";
    }
    if (div.lastElementChild !== host) div.append(host);
    host.replaceChildren(
      ...flags.map(({ id, box }) => {
        const button = document.createElement("button");
        button.type = "button";
        button.className = "pt-flag";
        button.dataset.paragraph = id;
        button.textContent = "Bị từ chối";
        button.setAttribute("aria-label", "Chỗ sửa bị từ chối. Xem lý do");
        button.style.left = percent(box[0]);
        button.style.top = percent(box[1]);
        button.addEventListener("click", (e) => {
          e.stopPropagation();
          const r = button.getBoundingClientRect();
          const click: RejectedClick = { id, anchor: { top: r.top, bottom: r.bottom, left: r.left, right: r.right } };
          this.rejectedListeners.forEach((fn) => fn(click));
        });
        return button;
      }),
    );
  }

  /** Click point (screen px) → normalized position on the page. */
  private pointOnPage(pageDiv: HTMLElement, clientX: number, clientY: number): [number, number] {
    const r = pageDiv.getBoundingClientRect();
    return [
      (clientX - r.left - pageDiv.clientLeft) / (pageDiv.clientWidth || 1),
      (clientY - r.top - pageDiv.clientTop) / (pageDiv.clientHeight || 1),
    ];
  }

  private onClick(side: Side, e: MouseEvent): void {
    if (this.mode !== "split" || e.button !== 0) return;
    this.clickedParagraph = null;
    const down = this.down;
    this.down = null;
    if (down && Math.hypot(e.clientX - down.x, e.clientY - down.y) > CLICK_SLOP_PX) return; // dragging to select, not a click
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed && sel.toString().trim()) return; // a double/triple click selected text: the selection path handles it
    const target = e.target as Element | null;
    if (target?.closest("a, button, input, textarea, select, .annotationLayer section")) return;
    const pageDiv = target?.closest<HTMLElement>(".page");
    const page = Number(pageDiv?.dataset.pageNumber);
    if (!pageDiv || !page || !this.map) {
      this.clearActive();
      this.clickListeners.forEach((fn) => fn(null));
      return;
    }
    const view = this.panes[side].viewer.getPageView(page - 1);
    const rotation = normalizeRotation(view?.viewport?.rotation ?? 0);
    const [x, y] = this.pointOnPage(pageDiv, e.clientX, e.clientY);
    const highlight = hitHighlight(this.highlights, side, page, x, y);
    const hit = this.map.hitTest(side, page, x, y, rotation) ?? (highlight ? this.map.byId(highlight.paragraph_id) : null);
    if (hit) this.activate(hit.id, ["src", "dst"], [otherSide(side)]);
    else this.clearActive();
    // the clicked paragraph counts as selected (handed on by readSelection)
    if (hit) this.clickedParagraph = { ...this.paragraphSelection(side, hit, pageDiv, page, rotation), highlightId: highlight?.id };
    const click = hit || highlight ? { id: hit?.id ?? "", side, x: e.clientX, y: e.clientY, highlightId: highlight?.id } : null;
    this.clickListeners.forEach((fn) => fn(click));
  }

  /**
   * Paragraph `para` on side `side` as a selection, as if its text had been selected by hand: the text-layer nodes whose first line falls
   * inside the paragraph on the clicked page (both panes show a paragraph on a single page). When the text layer is not drawn yet, the
   * paragraph's boxes and its text from the map stand in.
   */
  private paragraphSelection(side: Side, para: ParagraphRecord, pageDiv: HTMLElement, page: number, rotation: Rotation): PaneSelection {
    const rects: Box[] = [];
    const chunks: { text: string; top: number }[] = [];
    const layer = pageDiv.querySelector(".textLayer");
    if (layer && this.map) {
      const walker = document.createTreeWalker(layer, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        const text = node.textContent ?? "";
        if (!text.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(node);
        const own = rangeRectsOnPage(range, pageDiv);
        const first = own[0];
        if (!first || this.map.hitTest(side, page, (first[0] + first[2]) / 2, (first[1] + first[3]) / 2, rotation)?.id !== para.id)
          continue;
        rects.push(...own);
        chunks.push({ text, top: first[1] });
      }
    }
    const found = rects.length > 0 && chunks.length > 0;
    const text = found ? joinChunks(chunks) : cleanText(side === "src" ? para.src_text : para.dst_text);
    const partRects = found ? mergeRects(rects) : (this.map?.boxes(para, side) ?? []).map((b) => rotateBox(b, rotation));
    const anchor = boxesOnScreen(partRects, pageDiv);
    return { side, text, parts: [{ page, rotation, rects: partRects, text }], paragraph: para, anchor, origin: "click" };
  }

  /** Read the window's current selection and notify the listener (null when empty or outside both panes). */
  readSelection(): void {
    const picked = this.mode === "off" ? null : this.currentSelection();
    // the click on a paragraph already highlighted it on both sides; only a hand selection lights up the other side here
    if (picked?.paragraph && picked.side && this.mode === "split") {
      const { side, paragraph } = picked;
      const part = picked.parts.find((p) => p.page === paragraph.page);
      const text = part && { side, page: part.page, text: part.text, rects: part.rects };
      this.activate(paragraph.id, [otherSide(side)], [otherSide(side)], text);
    }
    const result = picked ?? (this.mode === "off" ? null : this.clickedParagraph);
    this.clickedParagraph = null;
    this.selectListeners.forEach((fn) => fn(result));
  }

  private currentSelection(): PaneSelection | null {
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) return null;
    const range = sel.getRangeAt(0);
    const sideEntry = (["src", "dst"] as const).find((s) => this.panes[s].container.contains(range.commonAncestorContainer));
    if (!sideEntry) return null;
    const pane = this.panes[sideEntry];
    const parts = selectionParts(range, (page) => normalizeRotation(pane.viewer.getPageView(page - 1)?.viewport?.rotation ?? 0));
    const text = cleanText(sel.toString());
    if (!text || !parts.length) return null;
    const box = range.getBoundingClientRect();
    const side = this.mode === "split" ? this.sideOf(pane) : null;
    const paragraph = side && this.map ? this.map.fromSelection(side, parts) : null;
    const anchor = { top: box.top, bottom: box.bottom, left: box.left, right: box.right };
    return { side, text, parts, paragraph, anchor, origin: "drag" };
  }

  /** Text of page `page` (1-based) on side `side` of the open document; null if not open or unreadable. */
  pageText(side: Side, page: number): Promise<PageText | null> {
    const doc = this.panes[side].doc;
    if (!doc || page < 1 || page > doc.numPages) return Promise.resolve(null);
    let perDoc = this.textCache.get(doc);
    if (!perDoc) this.textCache.set(doc, (perDoc = new Map()));
    let cached = perDoc.get(page);
    if (!cached) {
      cached = (async () => {
        const pdfPage = await doc.getPage(page);
        const content = await pdfPage.getTextContent();
        const viewport = pdfPage.getViewport({ scale: 1 });
        return { spans: spansFromTextContent(content.items, viewport), rotation: normalizeRotation(viewport.rotation) };
      })().catch((error) => {
        console.warn(`Không đọc được chữ trang ${page}:`, error);
        return null;
      });
      perDoc.set(page, cached);
    }
    return cached;
  }
}

/** Screen box (px) around boxes normalized to a page div. */
function boxesOnScreen(boxes: readonly Box[], pageDiv: HTMLElement): PaneSelection["anchor"] {
  const r = pageDiv.getBoundingClientRect();
  const w = pageDiv.clientWidth || 1;
  const h = pageDiv.clientHeight || 1;
  const x0 = r.left + pageDiv.clientLeft;
  const y0 = r.top + pageDiv.clientTop;
  return {
    top: y0 + Math.min(...boxes.map((b) => b[1])) * h,
    bottom: y0 + Math.max(...boxes.map((b) => b[3])) * h,
    left: x0 + Math.min(...boxes.map((b) => b[0])) * w,
    right: x0 + Math.max(...boxes.map((b) => b[2])) * w,
  };
}

const HIGHLIGHT_HIT_PAD = 0.002;

/** Highlight of side `side` on page `page` under the normalized point (x, y) in the display frame; the most recently created one is on top. */
export function hitHighlight(list: readonly Highlight[], side: Side, page: number, x: number, y: number): Highlight | null {
  for (let i = list.length - 1; i >= 0; i--) {
    const h = list[i]!;
    if (h.side !== side || h.page !== page) continue;
    if (
      h.rects.some(
        (r) =>
          x >= r[0] - HIGHLIGHT_HIT_PAD && x <= r[2] + HIGHLIGHT_HIT_PAD && y >= r[1] - HIGHLIGHT_HIT_PAD && y <= r[3] + HIGHLIGHT_HIT_PAD,
      )
    )
      return h;
  }
  return null;
}

/**
 * Split a selection by page: for each text node in the text layer that lies inside the selection, take the rectangles of the selected
 * part (text nodes only, not the box of the whole element, so there are no abnormally large rectangles), normalized to the page div.
 */
export function selectionParts(range: Range, rotationOf: (page: number) => Rotation): SelectionPartText[] {
  const root = range.commonAncestorContainer;
  const walker = document.createTreeWalker(root.nodeType === Node.TEXT_NODE ? root.parentNode! : root, NodeFilter.SHOW_TEXT);
  const byPage = new Map<number, { div: HTMLElement; rects: Box[]; chunks: { text: string; top: number }[] }>();
  for (let node = walker.currentNode.nodeType === Node.TEXT_NODE ? walker.currentNode : walker.nextNode(); node; node = walker.nextNode()) {
    if (!range.intersectsNode(node)) continue;
    const el = node.parentElement;
    if (!el?.closest(".textLayer")) continue;
    const pageDiv = el.closest<HTMLElement>(".page");
    const page = Number(pageDiv?.dataset.pageNumber);
    if (!pageDiv || !page) continue;
    const len = node.textContent?.length ?? 0;
    const start = node === range.startContainer ? range.startOffset : 0;
    const end = node === range.endContainer ? range.endOffset : len;
    if (end <= start) continue;
    const sub = document.createRange();
    sub.setStart(node, start);
    sub.setEnd(node, end);
    const entry = byPage.get(page) ?? { div: pageDiv, rects: [], chunks: [] };
    const own = rangeRectsOnPage(sub, pageDiv);
    entry.rects.push(...own);
    const top = Math.min(...own.map((b) => b[1]));
    entry.chunks.push({
      text: (node.textContent ?? "").slice(start, end),
      top: Number.isFinite(top) ? top : (entry.chunks[entry.chunks.length - 1]?.top ?? 0),
    });
    byPage.set(page, entry);
  }
  return [...byPage.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([page, e]) => ({ page, rotation: rotationOf(page), rects: mergeRects(e.rects), text: joinChunks(e.chunks) }))
    .filter((p) => p.rects.length > 0 && p.text);
}

/** Screen rectangles of `range`, normalized to the page div (0..1, display frame). */
function rangeRectsOnPage(range: Range, pageDiv: HTMLElement): Box[] {
  const r = pageDiv.getBoundingClientRect();
  const w = pageDiv.clientWidth || 1;
  const h = pageDiv.clientHeight || 1;
  const out: Box[] = [];
  for (const cr of Array.from(range.getClientRects())) {
    if (cr.width <= 0 || cr.height <= 0) continue;
    const x0 = (cr.left - r.left - pageDiv.clientLeft) / w;
    const y0 = (cr.top - r.top - pageDiv.clientTop) / h;
    out.push([x0, y0, x0 + cr.width / w, y0 + cr.height / h].map((v) => Math.min(Math.max(v, 0), 1)) as Box);
  }
  return out;
}

/** Join the text of the nodes: add a space on a new line, join directly on the same line (the text layer often splits mid-word). */
export function joinChunks(chunks: { text: string; top: number }[]): string {
  let out = "";
  let lastTop: number | null = null;
  for (const c of chunks) {
    if (lastTop !== null && Math.abs(c.top - lastTop) > 0.004 && !/\s$/.test(out)) out += " ";
    out += c.text;
    lastTop = c.top;
  }
  return cleanText(out);
}
