// Where the thread between a paragraph and its translation goes: from the inner edge of the original to the inner edge of the
// translation, at the middle of the part of each that is visible.

export interface ScreenRect {
  top: number;
  bottom: number;
  left: number;
  right: number;
}

export interface Point {
  x: number;
  y: number;
}

export interface PairThreadShape {
  a: Point;
  b: Point;
  /** SVG path: a curve leaving both ends horizontally. */
  d: string;
}

/** Less of a paragraph than this in view (px) counts as out of view. */
export const MIN_VISIBLE_PX = 4;

const clamp = (v: number, low: number, high: number) => Math.max(low, Math.min(high, v));

function end(box: ScreenRect, view: ScreenRect, x: number): Point | null {
  const top = Math.max(box.top, view.top);
  const bottom = Math.min(box.bottom, view.bottom);
  if (bottom - top < MIN_VISIBLE_PX) return null;
  return { x: clamp(x, view.left, view.right), y: (top + bottom) / 2 };
}

/** `views` are the two scrolling panes; `origin` is the top-left corner of the drawing surface. All in the same screen coordinates. */
export function pairThread(
  boxes: { src: ScreenRect | null; dst: ScreenRect | null },
  views: { src: ScreenRect; dst: ScreenRect },
  origin: Point,
): PairThreadShape | null {
  const { src, dst } = boxes;
  if (!src || !dst) return null;
  const from = end(src, views.src, src.right);
  const to = end(dst, views.dst, dst.left);
  if (!from || !to) return null;
  const a = { x: from.x - origin.x, y: from.y - origin.y };
  const b = { x: to.x - origin.x, y: to.y - origin.y };
  const mid = (a.x + b.x) / 2;
  return { a, b, d: `M${a.x} ${a.y}C${mid} ${a.y} ${mid} ${b.y} ${b.x} ${b.y}` };
}
