// Text of an edit shown on the page before its PDF is rebuilt: an opaque box over the paragraph with the new text in it. It is a preview, not the
// final layout: one font, no bold or italic, formulas as plain characters. The rebuilt PDF replaces it.
import type { Box } from "../translate/sidecar";

const PLACEHOLDER = /\{v?\d+\}/g;
const TAG = /<[^>]+>/g;
/** Stands for a formula whose characters could not be found in the current page text. */
export const FORMULA = "(công thức)";

/** `text` without whitespace, and for every kept character its position in `text`. */
function compact(text: string): { chars: string; at: number[] } {
  let chars = "";
  const at: number[] = [];
  for (let i = 0; i < text.length; i++) {
    if (/\s/.test(text[i]!)) continue;
    chars += text[i];
    at.push(i);
  }
  return { chars, at };
}

/**
 * Characters each formula placeholder of `raw` stands for, read from `shown`, the same paragraph as printed on the page: what lies between the
 * words around the placeholder. Stops at the first words not found, so a wrong match is never returned for the rest.
 */
export function placeholderText(raw: string, shown: string): Map<string, string> {
  const out = new Map<string, string>();
  const source = raw.replace(TAG, "");
  const names = source.match(PLACEHOLDER) ?? [];
  const words = source.split(PLACEHOLDER).map((s) => compact(s).chars);
  const { chars, at } = compact(shown);
  if (!chars.startsWith(words[0]!)) return out;
  let pos = words[0]!.length;
  for (let i = 0; i < names.length; i++) {
    const after = words[i + 1]!;
    // nothing between this placeholder and the next: their characters cannot be told apart
    if (!after && i < names.length - 1) return out;
    const end = after ? chars.indexOf(after, pos) : chars.length;
    if (end < 0) return out;
    out.set(names[i]!, end > pos ? shown.slice(at[pos]!, at[end - 1]! + 1) : "");
    pos = end + after.length;
  }
  return out;
}

/** The edit `next` as plain text: style tags dropped, formulas as the characters the page shows now. */
export function previewText(next: string, current: { dst_raw: string; dst_text: string }): string {
  const formulas = placeholderText(current.dst_raw, current.dst_text);
  return next
    .replace(TAG, "")
    .replace(PLACEHOLDER, (name) => formulas.get(name) ?? FORMULA)
    .replace(/\s+/g, " ")
    .trim();
}

const distance = (a: readonly number[], b: readonly number[]) =>
  Math.abs(a[0]! - b[0]!) + Math.abs(a[1]! - b[1]!) + Math.abs(a[2]! - b[2]!);

/** Paper and ink of a paragraph from its RGBA pixels: the most common colour, and the colour furthest from it. */
export function paperAndInk(data: ArrayLike<number>): { paper: string; ink: string } {
  const counts = new Map<number, { n: number; rgb: number[] }>();
  // a few thousand pixels are plenty, whatever the zoom
  const step = 4 * Math.max(1, Math.floor(data.length / 4 / 20000));
  for (let i = 0; i + 3 < data.length; i += step) {
    const rgb = [data[i]!, data[i + 1]!, data[i + 2]!];
    const key = ((rgb[0]! >> 3) << 10) | ((rgb[1]! >> 3) << 5) | (rgb[2]! >> 3);
    const seen = counts.get(key);
    if (seen) seen.n++;
    else counts.set(key, { n: 1, rgb });
  }
  let paper = { n: 0, rgb: [255, 255, 255] };
  for (const c of counts.values()) if (c.n > paper.n) paper = c;
  let ink = paper.rgb;
  for (const { rgb } of counts.values()) if (distance(rgb, paper.rgb) > distance(ink, paper.rgb)) ink = rgb;
  // no text under the box (or too faint to read): black on light paper, white on dark
  if (distance(ink, paper.rgb) < 120) ink = distance(paper.rgb, [0, 0, 0]) > 380 ? [0, 0, 0] : [255, 255, 255];
  return { paper: `rgb(${paper.rgb.join(", ")})`, ink: `rgb(${ink.join(", ")})` };
}

function sample(canvas: HTMLCanvasElement | null, box: Box): { paper: string; ink: string } {
  const white = { paper: "rgb(255, 255, 255)", ink: "rgb(0, 0, 0)" };
  const x = Math.floor(box[0] * (canvas?.width ?? 0));
  const y = Math.floor(box[1] * (canvas?.height ?? 0));
  const w = Math.floor((box[2] - box[0]) * (canvas?.width ?? 0));
  const h = Math.floor((box[3] - box[1]) * (canvas?.height ?? 0));
  if (!canvas || w < 1 || h < 1) return white;
  try {
    const data = canvas.getContext("2d")?.getImageData(x, y, w, h).data;
    return data ? paperAndInk(data) : white;
  } catch (error) {
    console.warn("Không đọc được màu của trang:", error);
    return white;
  }
}

/** Smallest and largest text size tried, in percent of the page height (`cqh`): about 3 pt to 48 pt on a Letter page. */
const MIN_SIZE = 0.4;
const MAX_SIZE = 6;

/** The largest size up to `max` at which `text` fits in `el`. */
function fitText(el: HTMLElement, text: string, max: number): number {
  el.textContent = text;
  const fits = (size: number) => {
    el.style.fontSize = `${size}cqh`;
    return el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth;
  };
  if (fits(max)) return max;
  let low = MIN_SIZE;
  let high = max;
  for (let i = 0; i < 9; i++) {
    const mid = (low + high) / 2;
    if (fits(mid)) low = mid;
    else high = mid;
  }
  return low;
}

export interface EditPreview {
  /** Box of the paragraph on the page, display frame, 0..1. */
  box: Box;
  text: string;
  /** Text printed there now: the size at which it fills the box is the size of the paragraph, and the new text is not drawn larger. */
  current: string;
  /** Headings are bold on almost every page; the rest is drawn regular. */
  bold?: boolean;
}

const place = (el: HTMLElement, [x0, y0, x1, y1]: Box) => {
  el.style.left = `${x0 * 100}%`;
  el.style.top = `${y0 * 100}%`;
  el.style.width = `${Math.max(x1 - x0, 0) * 100}%`;
  el.style.height = `${Math.max(y1 - y0, 0) * 100}%`;
};

/** Draws `previews` on a PDF.js page (none: removes the layer). Unchanged previews on an unchanged canvas are left as they are. */
export function drawPreviews(page: HTMLElement, previews: readonly EditPreview[]): void {
  let layer = page.querySelector<HTMLDivElement>(":scope > .pt-previews");
  if (!previews.length) {
    layer?.remove();
    return;
  }
  const signature = JSON.stringify(previews);
  if (layer?.dataset.signature === signature) return;
  if (!layer) {
    layer = document.createElement("div");
    layer.className = "pt-previews";
    page.append(layer);
  }
  layer.dataset.signature = signature;
  const canvas = page.querySelector("canvas");
  layer.replaceChildren();
  const shown = layer;
  const refits: (() => void)[] = [];
  for (const { box, text, current, bold } of previews) {
    const el = document.createElement("div");
    const { paper, ink } = sample(canvas, box);
    el.style.background = paper;
    el.style.color = ink;
    place(el, box);
    if (bold) el.style.fontWeight = "700";
    layer.append(el);
    const refit = () => fitText(el, text, fitText(el, current, MAX_SIZE));
    refit();
    refits.push(refit);
  }
  // the first preview makes the browser load the font: sizes measured with the stand-in font would cut the last lines off
  if (document.fonts?.status === "loading") void document.fonts.ready.then(() => shown.isConnected && refits.forEach((refit) => refit()));
}
