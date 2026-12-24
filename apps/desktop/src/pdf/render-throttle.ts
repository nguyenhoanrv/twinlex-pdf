// Hold PDF.js page rendering while a pane is flung past pages too fast to read.
//
// PDF.js draws every page that becomes visible, canvas and text layer, on the main thread, and finishes a draw even when the page is gone a
// moment later. A fast flick through a book therefore draws dozens of pages nobody sees, in both panes. Measured on WebKit at about six screens
// per second: 171% CPU and 361 pages drawn, against 42% CPU and the frame rate held at 60 when rendering waits; pages are drawn as soon as
// the scroll slows down. At reading speed (under the threshold) rendering is unchanged.

export interface ScrollSample {
  t: number;
  top: number;
}

/** Faster than this many pane heights per second counts as flinging. */
export const FLING_SCREENS_PER_SECOND = 3;
/** Scroll samples older than this are not used for the speed. */
const SPEED_WINDOW_MS = 150;
/** No scroll for this long means the pane has stopped. */
const STOPPED_MS = 100;
/** A held render is retried after this delay. */
const RETRY_MS = 120;

/** Whether the scroll samples show the pane is still moving faster than `FLING_SCREENS_PER_SECOND` at time `now`. */
export function isFlinging(samples: readonly ScrollSample[], now: number, paneHeight: number): boolean {
  const recent = samples.filter((s) => now - s.t <= SPEED_WINDOW_MS);
  if (recent.length < 2 || paneHeight <= 0) return false;
  const first = recent[0],
    last = recent[recent.length - 1];
  if (now - last.t > STOPPED_MS || last.t <= first.t) return false;
  const pxPerSecond = (Math.abs(last.top - first.top) / (last.t - first.t)) * 1000;
  return pxPerSecond > FLING_SCREENS_PER_SECOND * paneHeight;
}

interface RenderingQueue {
  renderHighestPriority(visible?: unknown): void;
}

/**
 * Wrap the viewer's rendering queue so that while `container` is flung, rendering waits and is retried shortly after. PDF.js asks the queue
 * for the next page after every scroll update and after every finished draw, so holding this one call is enough. Returns a function that
 * stops watching.
 */
export function holdRenderingWhileFlinging(
  container: HTMLElement,
  queue: RenderingQueue,
  now: () => number = () => performance.now(),
): () => void {
  const original = queue.renderHighestPriority;
  const render = original.bind(queue);
  let samples: ScrollSample[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  const onScroll = () => {
    const t = now();
    samples.push({ t, top: container.scrollTop });
    samples = samples.filter((s) => t - s.t <= SPEED_WINDOW_MS);
  };
  container.addEventListener("scroll", onScroll, { passive: true });
  queue.renderHighestPriority = (visible?: unknown) => {
    clearTimeout(timer);
    if (isFlinging(samples, now(), container.clientHeight)) {
      timer = setTimeout(() => queue.renderHighestPriority(), RETRY_MS);
      return;
    }
    render(visible);
  };
  return () => {
    container.removeEventListener("scroll", onScroll);
    clearTimeout(timer);
    queue.renderHighestPriority = original;
  };
}
