// Document card cover: page 1 rendered with PDF.js at a small width, plus the author from the PDF metadata (read at the same time).
//
// - Covers are rendered one at a time (a queue), only when the card enters the viewport (the component calls `load` itself).
// - Files larger than `MAX_COVER_BYTES` are not read (`stat` first); `getDocument` has image and canvas-area limits; each cover has a
//   timeout.
// - Failed covers are remembered by `mtime` in `covers.json` in the app data directory: the next app launch does not retry that PDF (so one
//   broken PDF does not hang the first screen on every launch); a changed file (different `mtime`) is retried.
import { readFile, stat } from "@tauri-apps/plugin-fs";
import { load as loadStore } from "@tauri-apps/plugin-store";
import { GlobalWorkerOptions, getDocument } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { PDFJS_ASSETS } from "../pdf/pdfjs-assets";

export const MAX_COVER_BYTES = 200 * 1024 * 1024;
export const COVER_TIMEOUT_MS = 15_000;
/** Cover image width (image px, already including Retina screen density). */
export const COVER_WIDTH = 360;
/** PDF.js skips images in the PDF with more pixels than this; the canvas may not exceed this many bytes. */
export const MAX_IMAGE_PIXELS = 4096 * 4096;
export const CANVAS_MAX_BYTES = 32 * 1024 * 1024;

export type Cover = { status: "ok"; url: string; author: string | null } | { status: "failed" } | { status: "too_big" };

export interface Rendered {
  url: string;
  author: string | null;
}

/** List of failed covers, keyed by path, with the file's `mtime` (ms) at the time of failure. */
export interface FailedCovers {
  get(pdf: string): Promise<number | null>;
  set(pdf: string, mtime: number): Promise<void>;
}

export interface CoverDeps {
  stat(pdf: string): Promise<{ size: number; mtime: number | null }>;
  read(pdf: string): Promise<Uint8Array>;
  /** Renders page 1; `signal` is aborted on timeout (PDF.js must stop). */
  render(data: Uint8Array, signal: AbortSignal): Promise<Rendered>;
  failed: FailedCovers;
  timeoutMs?: number;
}

export interface CoverLoader {
  /** Cover of `pdf`; calling it many times renders only once. Never throws. */
  load(pdf: string): Promise<Cover>;
  /** An already rendered cover (shown immediately, without the placeholder). */
  peek(pdf: string): Cover | undefined;
}

class Timeout extends Error {}

export function createCoverLoader(deps: CoverDeps): CoverLoader {
  const pending = new Map<string, Promise<Cover>>();
  const done = new Map<string, Cover>();
  let tail: Promise<unknown> = Promise.resolve();
  const timeoutMs = deps.timeoutMs ?? COVER_TIMEOUT_MS;

  async function build(pdf: string): Promise<Cover> {
    let mtime: number | null = null;
    try {
      const info = await deps.stat(pdf);
      mtime = info.mtime;
      if (info.size > MAX_COVER_BYTES) return { status: "too_big" };
      const failedAt = await deps.failed.get(pdf).catch(() => null);
      if (failedAt !== null && failedAt === mtime) return { status: "failed" };
      const data = await deps.read(pdf);
      const abort = new AbortController();
      let timer: ReturnType<typeof setTimeout> | undefined;
      const expired = new Promise<never>((_, reject) => {
        timer = setTimeout(() => {
          abort.abort();
          reject(new Timeout(`quá ${timeoutMs} ms`));
        }, timeoutMs);
      });
      try {
        const rendered = await Promise.race([deps.render(data, abort.signal), expired]);
        return { status: "ok", ...rendered };
      } finally {
        clearTimeout(timer);
      }
    } catch (error) {
      console.warn(`Không dựng được bìa của ${pdf}:`, error);
      if (mtime !== null) await deps.failed.set(pdf, mtime).catch((e) => console.warn("Không ghi được covers.json:", e));
      return { status: "failed" };
    }
  }

  return {
    load(pdf) {
      const known = pending.get(pdf);
      if (known) return known;
      const next = tail.then(() => build(pdf));
      tail = next.catch(() => undefined);
      const settled = next.then((cover) => {
        done.set(pdf, cover);
        return cover;
      });
      pending.set(pdf, settled);
      return settled;
    },
    peek: (pdf) => done.get(pdf),
  };
}

/** `covers.json` in the app data directory (store plugin). */
function storeFailedCovers(): FailedCovers {
  let store: ReturnType<typeof loadStore> | null = null;
  const open = () => (store ??= loadStore("covers.json", { defaults: {}, autoSave: true }));
  const KEY = "failed";
  const read = async (): Promise<Record<string, number>> => {
    const raw = await (await open()).get<Record<string, unknown>>(KEY);
    const out: Record<string, number> = {};
    if (raw && typeof raw === "object")
      for (const [k, v] of Object.entries(raw)) if (typeof v === "number" && Number.isFinite(v)) out[k] = v;
    return out;
  };
  return {
    async get(pdf) {
      return (await read())[pdf] ?? null;
    },
    async set(pdf, mtime) {
      const all = await read();
      all[pdf] = mtime;
      await (await open()).set(KEY, all);
    },
  };
}

/** Renders page 1 with PDF.js into a small JPEG image. */
async function renderFirstPage(data: Uint8Array, signal: AbortSignal): Promise<Rendered> {
  if (!GlobalWorkerOptions.workerSrc) GlobalWorkerOptions.workerSrc = workerUrl;
  const task = getDocument({ data, ...PDFJS_ASSETS, maxImageSize: MAX_IMAGE_PIXELS, canvasMaxAreaInBytes: CANVAS_MAX_BYTES });
  const stop = () => void task.destroy();
  signal.addEventListener("abort", stop, { once: true });
  try {
    const doc = await task.promise;
    const [page, meta] = await Promise.all([doc.getPage(1), doc.getMetadata().catch(() => null)]);
    const base = page.getViewport({ scale: 1 });
    const viewport = page.getViewport({ scale: COVER_WIDTH / base.width });
    const canvas = document.createElement("canvas");
    canvas.width = Math.ceil(viewport.width);
    canvas.height = Math.ceil(viewport.height);
    await page.render({ canvas, viewport }).promise;
    if (signal.aborted) throw new Timeout("đã hủy");
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.85));
    canvas.width = canvas.height = 0;
    if (!blob) throw new Error("canvas không xuất được ảnh");
    const author = (meta?.info as { Author?: unknown } | undefined)?.Author;
    return { url: URL.createObjectURL(blob), author: typeof author === "string" && author.trim() ? author.trim() : null };
  } finally {
    signal.removeEventListener("abort", stop);
    await task.destroy();
  }
}

/** The app-wide shared cover renderer. */
export const covers: CoverLoader = createCoverLoader({
  stat: async (pdf) => {
    const info = await stat(pdf);
    return { size: info.size, mtime: info.mtime ? info.mtime.getTime() : null };
  },
  read: (pdf) => readFile(pdf),
  render: renderFirstPage,
  failed: storeFailedCovers(),
});
