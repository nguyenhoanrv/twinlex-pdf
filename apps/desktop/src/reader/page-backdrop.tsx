import { cn } from "cn";
import { useEffect, useState, useSyncExternalStore } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import { covers, WIDE_WIDTH } from "@/library/doc-cover";
import type { Reader } from "../pdf/reader";

/** Wait this long on a page before drawing it, so scrolling through a book does not draw every page. */
const SETTLE_MS = 300;

const none = () => () => undefined;

/** The page being read of the original, dimmed, behind the status of a document that has no translation yet. */
export function PageBackdrop({ reader, pdf, title }: { reader: Reader | null; pdf: string; title: string }) {
  // the page number only: scrolling and zooming change the rest of the snapshot far more often
  const page = useSyncExternalStore(reader?.subscribe ?? none, () => Math.max(1, reader?.getSnapshot().page ?? 1));
  const [shown, setShown] = useState(page);
  // only a drawn page is worth showing; the loading and failure tiles of a cover would compete with the status card
  const [drawn, setDrawn] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setShown(page), SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [page]);
  return (
    <div className="pointer-events-none absolute inset-0 flex justify-center overflow-hidden p-4" aria-hidden="true">
      <CoverImage
        pdf={pdf}
        page={shown}
        width={WIDE_WIDTH}
        title={title}
        loader={covers}
        contain
        onCover={(_, cover) => setDrawn(cover.status === "ok")}
        className={cn("h-fit w-full max-w-2xl shadow-none filter-(--page-dim)", drawn ? "opacity-30" : "invisible")}
      />
    </div>
  );
}
