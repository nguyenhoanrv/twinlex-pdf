// Library: documents translated or opened in the app (`recents.json`), filtered by file name while typing.
import { count, parseSpec } from "../pdf/page-set";
import { baseName, type RecentView, setLastPage } from "../translate/client";
import { RETRY_DELAYS_MS, WriteQueue } from "./write-queue";

/**
 * Normalize for matching that ignores Vietnamese diacritics and case: decompose (NFD), drop every combining mark, đ/Đ to d,
 * lowercase, collapse whitespace. "Bài Báo Đầu" and "bai bao dau" give the same string.
 */
export function foldText(s: string): string {
  return s
    .normalize("NFD")
    .replace(/\p{M}+/gu, "")
    .replace(/[đĐ]/g, "d")
    .toLowerCase()
    .replace(/\s+/g, " ")
    .trim();
}

/** Timestamp (ms) of an ISO string; a broken string gives 0 (sorted last). */
const time = (iso: string): number => {
  const t = Date.parse(iso);
  return Number.isNaN(t) ? 0 : t;
};

/** Filter by file name (diacritic- and case-insensitive; every word of the search box must be in the name), then sort by most recently opened. */
export function filterLibrary(entries: readonly RecentView[], query: string): RecentView[] {
  const words = foldText(query).split(" ").filter(Boolean);
  const hits = words.length ? entries.filter((e) => words.every((w) => foldText(baseName(e.pdf)).includes(w))) : [...entries];
  return hits.sort((a, b) => time(b.opened_at) - time(a.opened_at));
}

/** Date and time like "24 thg 11, 2026, 13:35"; a broken string gives an empty string. */
export function formatDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleString("vi-VN", { dateStyle: "medium", timeStyle: "short" });
}

/** "N/634 trang đã dịch" for a translation that does not cover the whole book; an unreadable page string is kept as is. */
function translatedOf(pages: string, total: number | null): string {
  if (!total) return `đã dịch trang ${pages}`;
  try {
    return `${count(parseSpec(pages, total))}/${total} trang đã dịch`;
  } catch {
    return `đã dịch trang ${pages} trên ${total}`;
  }
}

/** Description of the translation used: model and translated pages. */
export function describeRecent(r: Pick<RecentView, "model" | "pages" | "total_pages">): string {
  const parts: string[] = [];
  if (r.pages) parts.push(translatedOf(r.pages, r.total_pages));
  else if (r.total_pages) parts.push(`${r.total_pages} trang`);
  if (r.model) parts.push(r.model);
  return parts.join(" · ");
}

/** How long after a page change the reading page is written (ms): scrolling through many pages writes only once. */
export const LAST_PAGE_DELAY_MS = 1000;

/**
 * Remember the reading page in the library (Rust `set_last_page`): written `delayMs` after the last page change, sequentially through `WriteQueue`
 * (a failed write is retried before it is reported). Switching to another document writes the previous document's page right away.
 */
export class LastPageSaver {
  private pending: { pdf: string; page: number } | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private readonly queue: WriteQueue<{ pdf: string; page: number } | null>;

  constructor(
    save: (pdf: string, page: number) => Promise<unknown> = setLastPage,
    private readonly delayMs = LAST_PAGE_DELAY_MS,
    onError: (error: unknown) => void = (error) => console.warn("Không ghi được trang đang đọc:", error),
    retryDelays: readonly number[] = RETRY_DELAYS_MS,
  ) {
    this.queue = new WriteQueue(
      async (value) => {
        if (value) await save(value.pdf, value.page);
      },
      () => this.pending,
      onError,
      retryDelays,
    );
  }

  report(pdf: string, page: number): void {
    if (!Number.isInteger(page) || page < 1) return;
    if (this.pending && this.pending.pdf !== pdf && this.timer) this.writeNow();
    if (this.pending?.pdf === pdf && this.pending.page === page) return;
    this.pending = { pdf, page };
    if (this.timer) clearTimeout(this.timer);
    this.timer = setTimeout(() => this.writeNow(), this.delayMs);
  }

  /** Write the pending page now (document closed, app exiting) and wait for the writes to finish. */
  flush(): Promise<void> {
    if (this.timer) this.writeNow();
    return this.queue.flush();
  }

  private writeNow(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    void this.queue.request();
  }
}
