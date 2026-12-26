import { CoverImage } from "@/components/shared/book-cover";
import { Progress } from "@/components/ui/progress";
import type { RecentView } from "../translate/client";
import type { CoverLoader } from "./doc-cover";
import { docTitle, readAt } from "./library-model";

/**
 * Continue reading row: at most three most recently read documents, "Trang X/Y · đọc lúc …" and a thin progress bar; clicking opens the
 * document (the reader reopens at the current page). In windows ≤900px the row scrolls horizontally within itself instead of pushing
 * the grid wider than the screen.
 */
export function ContinueRow({
  items,
  loader,
  now,
  onOpen,
}: {
  items: readonly RecentView[];
  loader: CoverLoader;
  now: Date;
  onOpen(pdf: string): void;
}) {
  if (!items.length) return null;
  return (
    <section aria-labelledby="continue-h" className="min-w-0">
      <h2 id="continue-h" className="mb-2 text-[15px] font-semibold">
        Đọc tiếp
      </h2>
      <ul className="grid grid-cols-[repeat(auto-fill,minmax(260px,1fr))] gap-3 max-[900px]:snap-x max-[900px]:snap-mandatory max-[900px]:auto-cols-[minmax(260px,72%)] max-[900px]:grid-flow-col max-[900px]:grid-cols-none max-[900px]:overflow-x-auto max-[900px]:overscroll-x-contain max-[900px]:pb-2">
        {items.map((r) => {
          const title = docTitle(r);
          const page = r.last_page ?? 1;
          const when = readAt(r.last_read_at, now);
          return (
            <li key={r.pdf} className="snap-start">
              <button
                type="button"
                onClick={() => onOpen(r.pdf)}
                aria-label={`Đọc tiếp ${title}, trang ${page}${r.total_pages ? ` trên ${r.total_pages}` : ""}`}
                className="grid w-full grid-cols-[56px_minmax(0,1fr)] items-center gap-3 rounded-lg bg-muted p-3 text-left transition-[transform,box-shadow,background-color] duration-200 ease-out outline-none hover:-translate-y-0.5 hover:bg-accent hover:shadow-md focus-visible:ring-3 focus-visible:ring-ring/50 motion-reduce:transition-none"
              >
                <CoverImage pdf={r.pdf} title={title} loader={loader} small />
                <span className="min-w-0">
                  <span className="line-clamp-2 text-[15px] leading-snug font-semibold">{title}</span>
                  <span className="mt-0.5 block text-xs text-muted-foreground">
                    Trang {page}
                    {r.total_pages ? `/${r.total_pages}` : ""}
                    {when ? ` · đọc ${when}` : ""}
                  </span>
                  {r.total_pages ? <Progress className="mt-2" value={(100 * page) / r.total_pages} aria-hidden="true" /> : null}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
