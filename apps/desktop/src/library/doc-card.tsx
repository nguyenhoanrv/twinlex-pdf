import { cn } from "cn";
import { EllipsisVertical, FileText } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Progress } from "@/components/ui/progress";
import { Skeleton } from "@/components/ui/skeleton";
import { formatDate } from "../state/library";
import type { Cover, CoverLoader } from "./doc-cover";
import type { DocView, StatusTone } from "./library-model";

const DOT: Record<StatusTone, string> = { ok: "bg-success", busy: "bg-primary", danger: "bg-destructive", none: "bg-muted-foreground/40" };
const TEXT: Record<StatusTone, string> = {
  ok: "text-foreground/80",
  busy: "text-primary",
  danger: "text-destructive",
  none: "text-muted-foreground",
};

/** Status dot with a label. */
export function StatusDot({ tone, label }: { tone: StatusTone; label: string }) {
  return (
    <span className={cn("inline-flex min-w-0 items-center gap-1.5 text-sm whitespace-nowrap", TEXT[tone])} data-tone={tone}>
      <span aria-hidden="true" className={cn("size-[7px] flex-none rounded-full", DOT[tone])} />
      <span className="truncate" title={label}>
        {label}
      </span>
    </span>
  );
}

/**
 * Page 1 image of the PDF: rendered when the element enters the viewport (`IntersectionObserver`), with a `skeleton` while rendering; on
 * render failure or an oversized file, a text tile with the document name is shown. `onCover` reports the result (so search can read
 * the author).
 */
export function CoverImage({
  pdf,
  title,
  loader,
  onCover,
  small = false,
}: {
  pdf: string;
  title: string;
  loader: CoverLoader;
  onCover?(pdf: string, cover: Cover): void;
  small?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [cover, setCover] = useState<Cover | undefined>(() => loader.peek(pdf));
  const report = useRef(onCover);
  report.current = onCover;

  useEffect(() => {
    const known = loader.peek(pdf);
    if (known) {
      setCover(known);
      report.current?.(pdf, known);
      return;
    }
    setCover(undefined);
    let alive = true;
    const start = () => {
      void loader.load(pdf).then((c) => {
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
  }, [pdf, loader]);

  return (
    <div
      ref={ref}
      className={cn(
        "relative aspect-[8.5/11] overflow-hidden bg-paper text-paper-foreground shadow-[0_1px_2px_rgb(0_0_0/12%),0_0_0_1px_rgb(0_0_0/6%)]",
        small ? "rounded-[2px]" : "rounded-[4px]",
      )}
    >
      {cover === undefined ? (
        <Skeleton className="absolute inset-0 rounded-none" aria-label="Đang dựng bìa" />
      ) : cover.status === "ok" ? (
        <img src={cover.url} alt="" className="absolute inset-0 size-full object-cover object-top" draggable={false} />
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

interface CardProps {
  doc: DocView;
  loader: CoverLoader;
  onOpen(pdf: string): void;
  onTranslate(pdf: string): void;
  onForget(doc: DocView): void;
  onCover?(pdf: string, cover: Cover): void;
  /** Multi-select documents for batch translation: with `onSelect` the card has a checkbox (shown on hover, always while selected). */
  selected?: boolean;
  selecting?: boolean;
  onSelect?(pdf: string, on: boolean): void;
}

/** Document card: cover (VI badge when translated), name, page count, reading progress, status dot, menu Open, Translate…, Forget. */
export function DocCard({ doc, loader, onOpen, onTranslate, onForget, onCover, selected = false, selecting = false, onSelect }: CardProps) {
  const r = doc.recent;
  const translated = doc.status === "done" || doc.status === "partial";
  const canOpen = r.pdf_exists;
  const meta = [r.total_pages ? `${r.total_pages} trang` : null, translated ? formatDate(r.date) : null].filter(Boolean).join(" · ");
  const reading = r.last_page !== null && r.total_pages ? r.last_page : null;
  return (
    <li className="group/doc relative grid grid-cols-1 content-start gap-3" data-status={doc.status}>
      <button
        type="button"
        className="grid gap-3 rounded-md text-left outline-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-default"
        onClick={() => onOpen(r.pdf)}
        disabled={!canOpen}
        aria-label={`${canOpen ? "Mở" : "Không mở được"} ${doc.title}`}
      >
        <div
          className={cn(
            "relative transition-[transform,box-shadow] duration-200 ease-out motion-reduce:transition-none",
            canOpen && "group-hover/doc:-translate-y-0.5 group-hover/doc:shadow-md",
            doc.status === "missing_pdf" && "opacity-50",
            (doc.status === "new" || doc.status === "waiting" || doc.status === "running") && "saturate-[.6]",
          )}
        >
          <CoverImage pdf={r.pdf} title={doc.title} loader={loader} onCover={onCover} />
          {translated && <Badge className="absolute top-2 right-2">VI</Badge>}
        </div>
        <span className="grid gap-1">
          <span className="line-clamp-2 text-[15px] leading-snug font-semibold text-foreground group-hover/doc:text-primary" title={r.pdf}>
            {doc.title}
          </span>
          {meta && <span className="truncate text-xs text-muted-foreground">{meta}</span>}
          {reading !== null && (
            <span className="grid gap-1">
              <span className="text-xs text-muted-foreground">
                Đang đọc trang {reading}/{r.total_pages}
              </span>
              <Progress value={(100 * reading) / r.total_pages!} aria-label={`Đã đọc tới trang ${reading} trên ${r.total_pages}`} />
            </span>
          )}
        </span>
      </button>
      {onSelect && (
        <Checkbox
          aria-label={`Chọn ${doc.title}`}
          checked={selected}
          onCheckedChange={(on) => onSelect(r.pdf, on)}
          className={cn(
            "absolute top-2 left-2 bg-background shadow-sm",
            !selecting && "opacity-0 group-hover/doc:opacity-100 focus-visible:opacity-100",
          )}
        />
      )}
      <div className="flex min-h-7 items-center justify-between gap-2">
        <StatusDot tone={doc.tone} label={doc.label} />
        <DropdownMenu>
          <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={`Thao tác với ${doc.title}`} />}>
            <EllipsisVertical />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem disabled={!canOpen} onClick={() => onOpen(r.pdf)}>
              Mở
            </DropdownMenuItem>
            <DropdownMenuItem disabled={!canOpen} onClick={() => onTranslate(r.pdf)}>
              Dịch…
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem variant="destructive" onClick={() => onForget(doc)}>
              Quên (không xóa file)
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </li>
  );
}
