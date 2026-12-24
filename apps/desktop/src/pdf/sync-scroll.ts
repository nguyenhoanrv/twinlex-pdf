import type { PdfPane } from "./viewer";

/** Reading position: page index (0-based) and fraction within the page (0 ≤ frac < 1), independent of each pane's zoom level. */
export interface ReadingPosition {
  page: number;
  frac: number;
}

function pageGeometry(pane: PdfPane, index: number): { top: number; pitch: number } | null {
  const view = pane.viewer.getPageView(index);
  if (!view?.div) return null;
  const top = view.div.offsetTop + view.div.clientTop;
  const next = pane.viewer.getPageView(index + 1);
  const pitch = next?.div ? next.div.offsetTop + next.div.clientTop - top : view.div.offsetHeight + 2 * view.div.clientTop;
  return { top, pitch: Math.max(pitch, 1) };
}

export function getPosition(pane: PdfPane): ReadingPosition {
  const scrollTop = pane.container.scrollTop;
  const count = pane.viewer.pagesCount;
  let page = 0;
  for (let i = 0; i < count; i++) {
    const g = pageGeometry(pane, i);
    if (!g || g.top > scrollTop + 1) break;
    page = i;
  }
  const g = pageGeometry(pane, page);
  if (!g) return { page: 0, frac: 0 };
  return { page, frac: Math.min(Math.max((scrollTop - g.top) / g.pitch, 0), 0.999) };
}

/** Set a pane's scroll position from a ReadingPosition and return the actual scrollTop after the browser clamps it. */
export function setPosition(pane: PdfPane, pos: ReadingPosition): number {
  const page = Math.min(Math.max(pos.page, 0), Math.max(pane.viewer.pagesCount - 1, 0));
  const g = pageGeometry(pane, page);
  if (!g) return pane.container.scrollTop;
  pane.container.scrollTop = g.top + pos.frac * g.pitch;
  return pane.container.scrollTop;
}

export interface SyncScroll {
  enabled: boolean;
  setEnabled(on: boolean): void;
  /** Snap `follower` to `leader`'s position immediately (used after opening a document or changing zoom). */
  align(leader: PdfPane, follower: PdfPane): void;
  /**
   * Scroll a pane to `top` programmatically (e.g. bringing the matching paragraph into view) WITHOUT dragging the other pane along:
   * the scroll from this very set is recognized as an echo and ignored, so there is no feedback loop.
   */
  scrollPane(pane: PdfPane, top: number): void;
  destroy(): void;
}

/**
 * Synchronize the scrolling of two panes by (page, fraction). Feedback loops are prevented by remembering the scrollTop we just set
 * on the target pane: a scroll event from the target with exactly that value is our own echo and is ignored, while any other
 * value is a real user scroll. Each pane coalesces events per requestAnimationFrame.
 */
export function createSyncScroll(a: PdfPane, b: PdfPane): SyncScroll {
  const expected = new Map<PdfPane, number>();
  const scheduled = new Set<PdfPane>();
  const state: SyncScroll = {
    enabled: true,
    setEnabled(on) {
      state.enabled = on;
      if (on) state.align(a, b);
    },
    align(leader, follower) {
      expected.set(follower, setPosition(follower, getPosition(leader)));
    },
    scrollPane(pane, top) {
      const before = pane.container.scrollTop;
      pane.container.scrollTop = Math.max(0, top);
      if (Math.abs(pane.container.scrollTop - before) >= 1) expected.set(pane, pane.container.scrollTop);
    },
    destroy() {
      for (const pane of [a, b]) pane.container.removeEventListener("scroll", handlers.get(pane)!);
    },
  };

  const handlers = new Map<PdfPane, () => void>();
  for (const [source, target] of [
    [a, b],
    [b, a],
  ] as const) {
    const onScroll = () => {
      if (!state.enabled) return;
      const echo = expected.get(source);
      if (echo !== undefined && Math.abs(source.container.scrollTop - echo) < 1) {
        expected.delete(source);
        return;
      }
      expected.delete(source);
      if (scheduled.has(source)) return;
      scheduled.add(source);
      requestAnimationFrame(() => {
        scheduled.delete(source);
        if (state.enabled) state.align(source, target);
      });
    };
    handlers.set(source, onScroll);
    source.container.addEventListener("scroll", onScroll, { passive: true });
  }
  return state;
}
