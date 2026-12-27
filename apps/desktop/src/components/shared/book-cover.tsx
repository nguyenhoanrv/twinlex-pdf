import { cn } from "cn";
import { FileText } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Skeleton } from "@/components/ui/skeleton";
import type { Cover, CoverLoader } from "@/library/doc-cover";

/**
 * Image of one page of a PDF (the cover by default): rendered when the element enters the viewport (`IntersectionObserver`), with a `skeleton` while rendering; on
 * render failure or an oversized file, a text tile with the document name is shown. `onCover` reports the result (so search can read
 * the author). The box is as wide as its parent.
 */
export function CoverImage({
  pdf,
  title,
  loader,
  page = 1,
  width,
  onCover,
  small = false,
  contain = false,
  natural = false,
  className,
}: {
  pdf: string;
  page?: number;
  /** Pixel width to render at; the cover width when absent. */
  width?: number;
  title: string;
  loader: CoverLoader;
  onCover?(pdf: string, cover: Cover): void;
  small?: boolean;
  /** Shows the whole page (a landscape page leaves blank paper above and below) instead of filling the book shape. */
  contain?: boolean;
  /** A landscape page gives the box its own shape instead of the book shape. */
  natural?: boolean;
  className?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [cover, setCover] = useState<Cover | undefined>(() => loader.peek(pdf, page, width));
  const report = useRef(onCover);
  report.current = onCover;

  useEffect(() => {
    const known = loader.peek(pdf, page, width);
    if (known) {
      setCover(known);
      report.current?.(pdf, known);
      return;
    }
    setCover(undefined);
    let alive = true;
    const start = () => {
      void loader.load(pdf, page, width).then((c) => {
        if (!alive) return;
        setCover(c);
        report.current?.(pdf, c);
      });
    };
    const el = ref.current;
    if (!el || typeof IntersectionObserver !== "function") {
      start();
      return () => {
        alive = false;
      };
    }
    const io = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        io.disconnect();
        start();
      }
    });
    io.observe(el);
    return () => {
      alive = false;
      io.disconnect();
    };
  }, [pdf, page, width, loader]);

  // Filling the upright book shape would cut both sides off a landscape page
  const ratio = cover?.status === "ok" && cover.ratio !== undefined && cover.ratio > 1 ? cover.ratio : null;

  return (
    <div
      ref={ref}
      className={cn("relative aspect-[1120/1584] overflow-hidden rounded-[2px] bg-paper text-paper-foreground shadow-cover", className)}
      style={natural && ratio !== null ? { aspectRatio: ratio } : undefined}
    >
      {cover === undefined ? (
        <Skeleton className="absolute inset-0 rounded-none" aria-label="Đang dựng bìa" />
      ) : cover.status === "ok" ? (
        <img
          src={cover.url}
          alt=""
          className={cn("absolute inset-0 size-full", contain || ratio !== null ? "object-contain" : "object-cover object-top")}
          draggable={false}
        />
      ) : (
        <div
          className={cn(
            "absolute inset-0 grid content-start justify-items-center gap-2 text-center font-serif font-bold",
            small ? "p-1.5 text-[6.5px] leading-tight" : "p-[13%_11%] text-[11.5px] leading-tight",
          )}
          data-cover={cover.status}
        >
          {!small && <FileText className="size-5 text-muted-foreground" aria-hidden="true" />}
          <span className="line-clamp-4 break-words">{title}</span>
        </div>
      )}
    </div>
  );
}
