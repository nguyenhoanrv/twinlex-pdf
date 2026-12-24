// Positioning of the floating bar and floating cards on the page: the anchor rectangle (viewport coordinates), the usable top edge
// (below the title bar), the opening side fixed once at open time, and in a narrow window the card becomes a bottom drawer.

/** Rectangle (px, viewport coordinates) the floating element attaches to: the selection, or the spot just clicked (top = bottom, left = right). */
export interface AnchorRect {
  top: number;
  bottom: number;
  left: number;
  right: number;
}

/** Below this window width the Explain and Note cards slide up from the bottom (the 560 px breakpoint listed in shell/app-shell.tsx). */
export const COMPACT_QUERY = "(max-width: 559.98px)";

/** Gap kept from the window edges and from the anchor (px). */
export const EDGE = 8;

/** A card is never shorter than this, even when less space is available (px). */
const MIN_CARD_HEIGHT = 160;

export const isCompact = (): boolean => typeof window.matchMedia === "function" && window.matchMedia(COMPACT_QUERY).matches;

/** Virtual anchor for Base UI: Floating UI re-reads the rectangle on every position computation. */
export function virtualAnchor({ top, bottom, left, right }: AnchorRect): { getBoundingClientRect(): DOMRect } {
  return { getBoundingClientRect: () => new DOMRect(left, top, right - left, bottom - top) };
}

/** Turns a click point into an empty rectangle. */
export const pointAnchor = (x: number, y: number): AnchorRect => ({ top: y, bottom: y, left: x, right: x });

/**
 * Bottom edge of the visible title bar (px, viewport coordinates); 0 when there is none (Focus mode). Floating elements must not
 * cover the title bar.
 */
export function topLimit(doc: Document = document): number {
  for (const header of doc.querySelectorAll<HTMLElement>("header")) {
    const r = header.getBoundingClientRect();
    if (r.height > 0 && r.top <= EDGE) return Math.max(0, r.bottom);
  }
  return 0;
}

/** Padding used when avoiding edges: the top is measured from the bottom edge of the title bar. */
export const collisionPadding = (limit: number) => ({ top: limit + EDGE, left: EDGE, right: EDGE, bottom: EDGE });

export interface Placement {
  side: "top" | "bottom";
  /** Maximum card height on the chosen side, so a growing card (streaming answer) does not overflow the window. */
  maxHeight: number;
}

/**
 * Opening side of the card, fixed once at open time: above if there is room for `needed` px or more room above than below,
 * otherwise below. The edge next to the anchor stays put, so growth extends away from the selected text instead of covering it,
 * and the card does not flip back and forth.
 */
export function placeCard(anchor: AnchorRect, needed: number, limit: number, viewportHeight: number = window.innerHeight): Placement {
  const above = anchor.top - limit - EDGE;
  const below = viewportHeight - anchor.bottom - EDGE;
  if (above >= needed + EDGE || above > below) return { side: "top", maxHeight: Math.max(MIN_CARD_HEIGHT, above - 2 * EDGE) };
  return { side: "bottom", maxHeight: Math.max(MIN_CARD_HEIGHT, below - 2 * EDGE) };
}

/** Bounding box of the drawn highlight boxes of highlight `id` on the page; null when its page is not rendered yet. */
export function highlightRect(id: string, doc: Document = document): AnchorRect | null {
  let out: AnchorRect | null = null;
  for (const el of doc.querySelectorAll<HTMLElement>(`[data-highlight="${CSS.escape(id)}"]`)) {
    const r = el.getBoundingClientRect();
    if (!r.width && !r.height) continue;
    out = out
      ? {
          top: Math.min(out.top, r.top),
          bottom: Math.max(out.bottom, r.bottom),
          left: Math.min(out.left, r.left),
          right: Math.max(out.right, r.right),
        }
      : { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
  }
  return out;
}

/** Centre of the window, below the title bar: the anchor when it is unknown where the highlight is on screen. */
export const centerAnchor = (): AnchorRect => pointAnchor(window.innerWidth / 2, Math.max(topLimit() + 120, window.innerHeight / 3));
