// Page images outside the reader (book covers, small pages of the Library): a page (by default page 1) rendered with PDF.js at a small width, plus the author from the PDF metadata (read at the same time).
//
// - Covers are rendered one at a time (a queue), only when the card enters the viewport (the component calls `load` itself).
// - Files larger than `MAX_COVER_BYTES` are not read (`stat` first); `getDocument` has image and canvas-area limits; each cover has a
//   timeout.
// - The last PDF stays open for a moment, so a run of pages from one book reads and parses the file once.
// - The number of images kept is bounded; the oldest ones are released. Translations are dropped when a job rewrites them.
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
/** Width of the two large pages of "reading now", which are shown zoomed in. */
export const WIDE_WIDTH = 1000;
/** PDF.js skips images in the PDF with more pixels than this; the canvas may not exceed this many bytes. */
export const MAX_IMAGE_PIXELS = 4096 * 4096;
export const CANVAS_MAX_BYTES = 32 * 1024 * 1024;
/** Images kept in memory: small ones (covers, thumbnails) and large ones (reading now, note clips, page backdrop). */
export const MAX_SMALL_IMAGES = 400;
export const MAX_WIDE_IMAGES = 24;
/** How long the last PDF stays open after its last page was drawn. */
export const SOURCE_IDLE_MS = 5_000;

export type Cover = { status: "ok"; url: string; author: string | null; ratio?: number } | { status: "failed" } | { status: "too_big" };

export interface Rendered {
  url: string;
  author: string | null;
  /** Width divided by height of the page. */
  ratio?: number;
}

/** List of failed covers, keyed by path, with the file's `mtime` (ms) at the time of failure. */
export interface FailedCovers {
  get(pdf: string): Promise<number | null>;
  set(pdf: string, mtime: number): Promise<void>;
}

/** An opened PDF: `render` draws one page (from 1); `signal` is aborted on timeout (PDF.js must stop). */
export interface PageSource {
  render(signal: AbortSignal, page: number, width: number): Promise<Rendered>;
  close(): void;
}

export interface CoverDeps {
  stat(pdf: string): Promise<{ size: number; mtime: number | null }>;
  read(pdf: string): Promise<Uint8Array>;
  open(data: Uint8Array, signal: AbortSignal): Promise<PageSource>;
  /** Frees the memory of an image that is no longer kept. */
  release?(url: string): void;
  failed: FailedCovers;
  timeoutMs?: number;
}

export interface CoverLoader {
  /** Image of `page` of `pdf`; calling it many times renders only once. Never throws. */
  load(pdf: string, page?: number, width?: number): Promise<Cover>;
  /** An already rendered image (shown immediately, without the placeholder). */
  peek(pdf: string, page?: number, width?: number): Cover | undefined;
  /** Drops every image of a translated PDF: a finished job may have rewritten it under the same name. */
  forgetTranslations?(): void;
}

class Timeout extends Error {}

export function createCoverLoader(deps: CoverDeps): CoverLoader {
  const pending = new Map<string, Promise<Cover>>();
  /** Insertion order is the order of last use. */
  const done = new Map<string, { cover: Cover; pdf: string; wide: boolean }>();
  let tail: Promise<unknown> = Promise.resolve();
  const timeoutMs = deps.timeoutMs ?? COVER_TIMEOUT_MS;
  let opened: { pdf: string; mtime: number | null; source: PageSource } | null = null;
  let idle: ReturnType<typeof setTimeout> | undefined;

  const keyOf = (pdf: string, page: number, width: number) =>
    `${page === 1 ? pdf : `${pdf}#${page}`}${width === COVER_WIDTH ? "" : `@${width}`}`;

  function closeSource() {
    clearTimeout(idle);
    opened?.source.close();
    opened = null;
  }

  function drop(key: string) {
    const entry = done.get(key);
    if (entry?.cover.status === "ok") deps.release?.(entry.cover.url);
    done.delete(key);
    pending.delete(key);
  }

  function keep(key: string, pdf: string, width: number, cover: Cover) {
    const wide = width > COVER_WIDTH;
    done.set(key, { cover, pdf, wide });
    const same = [...done].filter(([, e]) => e.wide === wide);
    for (const [old] of same.slice(0, Math.max(0, same.length - (wide ? MAX_WIDE_IMAGES : MAX_SMALL_IMAGES)))) drop(old);
  }

  async function build(pdf: string, page: number, width: number): Promise<Cover> {
    const key = keyOf(pdf, page, width);
    let mtime: number | null = null;
    clearTimeout(idle);
    try {
      const info = await deps.stat(pdf);
      mtime = info.mtime;
      if (info.size > MAX_COVER_BYTES) return { status: "too_big" };
      const failedAt = await deps.failed.get(key).catch(() => null);
      if (failedAt !== null && failedAt === mtime) return { status: "failed" };
      const reuse = opened && opened.pdf === pdf && opened.mtime === mtime ? opened.source : null;
      if (!reuse) closeSource();
      const data = reuse ? null : await deps.read(pdf);
      const abort = new AbortController();
      let timer: ReturnType<typeof setTimeout> | undefined;
      const expired = new Promise<never>((_, reject) => {
        timer = setTimeout(() => {
          abort.abort();
          reject(new Timeout(`quá ${timeoutMs} ms`));
        }, timeoutMs);
      });
      const draw = async () => {
        let source = reuse;
        if (!source) {
          source = await deps.open(data as Uint8Array, abort.signal);
          if (abort.signal.aborted) {
            source.close();
            throw new Timeout("đã hủy");
          }
          opened = { pdf, mtime, source };
        }
        return source.render(abort.signal, page, width);
      };
      try {
        const rendered = await Promise.race([draw(), expired]);
        return { status: "ok", ...rendered };
      } finally {
        clearTimeout(timer);
      }
    } catch (error) {
      closeSource();
      console.warn(`Không dựng được bìa của ${pdf}:`, error);
      if (mtime !== null) await deps.failed.set(key, mtime).catch((e) => console.warn("Không ghi được covers.json:", e));
      return { status: "failed" };
    } finally {
      if (opened) idle = setTimeout(closeSource, SOURCE_IDLE_MS);
    }
  }

  return {
    load(pdf, page = 1, width = COVER_WIDTH) {
      const key = keyOf(pdf, page, width);
      const known = pending.get(key);
      if (known) return known;
      const next = tail.then(() => build(pdf, page, width));
      tail = next.catch(() => undefined);
      const settled: Promise<Cover> = next.then((cover) => {
        // forgotten while it was being drawn: hand it to the caller, do not keep it
        if (pending.get(key) === settled) keep(key, pdf, width, cover);
        return cover;
      });
      pending.set(key, settled);
      return settled;
    },
    peek(pdf, page = 1, width = COVER_WIDTH) {
      const key = keyOf(pdf, page, width);
      const entry = done.get(key);
      if (!entry) return undefined;
      done.delete(key);
      done.set(key, entry);
      return entry.cover;
    },
    forgetTranslations() {
      if (opened && isTranslation(opened.pdf)) closeSource();
      for (const [key, entry] of [...done]) if (isTranslation(entry.pdf)) drop(key);
      for (const key of [...pending.keys()]) if (isTranslation(key.replace(/(#\d+)?(@\d+)?$/, ""))) pending.delete(key);
    },
  };
}

const isTranslation = (pdf: string) => pdf.endsWith(".mono.pdf");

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

/** Opens a PDF with PDF.js; each page is drawn into a small JPEG image. */
async function openPdfSource(data: Uint8Array, signal: AbortSignal): Promise<PageSource> {
  if (!GlobalWorkerOptions.workerSrc) GlobalWorkerOptions.workerSrc = workerUrl;
  const task = getDocument({ data, ...PDFJS_ASSETS, maxImageSize: MAX_IMAGE_PIXELS, canvasMaxAreaInBytes: CANVAS_MAX_BYTES });
  const close = () => void task.destroy();
  signal.addEventListener("abort", close, { once: true });
  try {
    const doc = await task.promise;
    const meta = await doc.getMetadata().catch(() => null);
    const raw = (meta?.info as { Author?: unknown } | undefined)?.Author;
    const author = typeof raw === "string" && raw.trim() ? raw.trim() : null;
    return {
      close,
      async render(renderSignal, pageNumber, width) {
        renderSignal.addEventListener("abort", close, { once: true });
        try {
          const page = await doc.getPage(Math.min(Math.max(1, pageNumber), doc.numPages));
          const base = page.getViewport({ scale: 1 });
          const viewport = page.getViewport({ scale: width / base.width });
          const canvas = document.createElement("canvas");
          canvas.width = Math.ceil(viewport.width);
          canvas.height = Math.ceil(viewport.height);
          await page.render({ canvas, viewport }).promise;
          if (renderSignal.aborted) throw new Timeout("đã hủy");
          const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.85));
          canvas.width = canvas.height = 0;
          page.cleanup();
          if (!blob) throw new Error("canvas không xuất được ảnh");
          return { url: URL.createObjectURL(blob), author, ratio: base.width / base.height };
        } finally {
          renderSignal.removeEventListener("abort", close);
        }
      },
    };
  } catch (error) {
    close();
    throw error;
  } finally {
    signal.removeEventListener("abort", close);
  }
}

/** The app-wide shared cover renderer. */
export const covers: CoverLoader = createCoverLoader({
  stat: async (pdf) => {
    const info = await stat(pdf);
    return { size: info.size, mtime: info.mtime ? info.mtime.getTime() : null };
  },
  read: (pdf) => readFile(pdf),
  open: openPdfSource,
  release: (url) => URL.revokeObjectURL(url),
  failed: storeFailedCovers(),
});
