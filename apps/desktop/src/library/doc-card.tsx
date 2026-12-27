// One book on the shelf: its cover with a thickness that grows with the page count, quick actions on hover, and a menu (button and
// right click) with everything the hover offers, for touch screens.
import { cn } from "cn";
import { EllipsisVertical } from "lucide-react";
import { useState } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import { StatusDot } from "@/components/shared/status-dot";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger } from "@/components/ui/context-menu";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import type { Cover, CoverLoader } from "./doc-cover";
import { type DocView, monoOf, translatedPageOf } from "./library-model";

export interface DocActions {
  onOpen(pdf: string): void;
  onTranslate(pdf: string): void;
  onForget(doc: DocView): void;
  /** Choose the new place of an original that was moved. */
  onRelink(doc: DocView): void;
}

interface CardProps extends DocActions {
  doc: DocView;
  loader: CoverLoader;
  /** Author from the PDF metadata, once the cover was read. */
  author: string | null;
  onCover?(pdf: string, cover: Cover): void;
  /** Multi-select documents for batch translation: with `onSelect` the card has a checkbox (shown on hover, always while selected). */
  selected?: boolean;
  selecting?: boolean;
  onSelect?(pdf: string, on: boolean): void;
}

interface Action {
  label: string;
  run(): void;
  destructive?: boolean;
}

/** The first translated page, shown peeking out from behind the cover. */
function peekPage(doc: DocView): number | null {
  const translated = translatedPageOf(doc.recent);
  for (let page = 1; page <= (doc.recent.total_pages ?? 1); page++) if (translated(page)) return page;
  return null;
}

export function DocCard({
  doc,
  loader,
  author,
  onOpen,
  onTranslate,
  onForget,
  onRelink,
  onCover,
  selected = false,
  selecting = false,
  onSelect,
}: CardProps) {
  const r = doc.recent;
  const [hovered, setHovered] = useState(false);
  const canOpen = r.pdf_exists;
  const busy = doc.status === "running" || doc.status === "waiting";
  const translated = r.status === "ok" && r.outputs_exist;
  const complete = doc.status === "done";
  const peek = peekPage(doc);
  const thickness = Math.min(9, 2 + Math.round((r.total_pages ?? 8) / 8));
  const readLabel = r.last_page ? `Đọc trang ${r.last_page}` : "Đọc";
  const translateLabel = translated ? "Dịch tiếp" : "Dịch";

  const actions: Action[] = canOpen
    ? [{ label: "Mở", run: () => onOpen(r.pdf) }, ...(busy ? [] : [{ label: "Dịch…", run: () => onTranslate(r.pdf) }])]
    : [{ label: "Tìm lại file gốc…", run: () => onRelink(doc) }];
  if (!busy) actions.push({ label: "Bỏ khỏi thư viện", run: () => onForget(doc), destructive: true });

  return (
    <li className="group/book relative min-w-0" data-status={doc.status} onPointerEnter={() => setHovered(true)}>
      <ContextMenu>
        <ContextMenuTrigger render={<div />}>
          <button
            type="button"
            className="block w-full rounded-sm text-left outline-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-default"
            onClick={() => onOpen(r.pdf)}
            onFocus={() => setHovered(true)}
            disabled={!canOpen}
            aria-label={`${canOpen ? "Mở" : "Không mở được"} ${doc.title}`}
          >
            {/* The plank of the shelf runs under every slot; the grid clips it at its edges */}
            <span className="relative z-1 flex aspect-[1120/1584] items-end after:pointer-events-none after:absolute after:top-full after:-left-12 after:-z-1 after:h-2 after:w-[200vw] after:bg-linear-to-b after:from-shelf-edge after:to-shelf after:shadow-[0_8px_14px_-5px_rgb(19_26_42/30%)]">
              <span
                className={cn(
                  "relative isolate block w-full origin-bottom transition-transform duration-200 ease-out motion-reduce:transition-none",
                  canOpen && "group-focus-within/book:-translate-y-2.5 group-hover/book:-translate-y-2.5 motion-reduce:translate-none!",
                  !canOpen && "opacity-50 grayscale",
                )}
              >
                {peek !== null && hovered && (
                  <span className="absolute inset-x-0 top-0 -z-1 origin-bottom-left opacity-0 transition duration-200 group-focus-within/book:translate-x-3 group-focus-within/book:-translate-y-1 group-focus-within/book:rotate-5 group-focus-within/book:opacity-100 group-hover/book:translate-x-3 group-hover/book:-translate-y-1 group-hover/book:rotate-5 group-hover/book:opacity-100 motion-reduce:transition-none">
                    <CoverImage pdf={monoOf(r)} page={peek} title={doc.title} loader={loader} natural />
                  </span>
                )}
                <CoverImage pdf={r.pdf} title={doc.title} loader={loader} onCover={onCover} natural className="filter-(--page-dim)" />
                {/* Spine shading and page edges */}
                <span
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-y-0 left-0 w-3 bg-linear-to-r from-[#131a2a]/20 via-[#131a2a]/5 to-transparent"
                />
                <span
                  aria-hidden="true"
                  className="absolute top-[3px] bottom-0 left-full rounded-r-[2px] bg-[repeating-linear-gradient(90deg,#f4f6fa_0_1px,#a9b3c4_1px_2px)] filter-(--page-dim)"
                  style={{ width: thickness }}
                />
              </span>
            </span>
            <span className="grid min-h-24 content-start gap-1 pt-6">
              <b className="line-clamp-2 font-heading text-[17px] leading-snug font-semibold break-words" title={r.pdf}>
                {doc.title}
              </b>
              <small className="truncate text-[13px] text-muted-foreground">
                {author ?? (r.total_pages ? `${r.total_pages} trang` : " ")}
              </small>
            </span>
          </button>
        </ContextMenuTrigger>
        <ContextMenuContent>
          {actions.map((a) => (
            <ContextMenuItem key={a.label} variant={a.destructive ? "destructive" : "default"} onClick={a.run}>
              {a.label}
            </ContextMenuItem>
          ))}
        </ContextMenuContent>
      </ContextMenu>
      {canOpen && !busy && (
        <div
          data-overlap-ok=""
          className="pointer-events-none absolute inset-x-0 top-0 z-2 flex aspect-[1120/1584] translate-y-1.5 items-end justify-center gap-1.5 px-2 pb-6 opacity-0 transition duration-150 group-focus-within/book:translate-y-0 group-focus-within/book:opacity-100 group-hover/book:translate-y-0 group-hover/book:opacity-100 motion-reduce:transition-none [@media(hover:none)]:hidden"
        >
          {translated && (
            <Button size="sm" className="pointer-events-auto shadow-pop" onClick={() => onOpen(r.pdf)} tabIndex={-1}>
              {readLabel}
            </Button>
          )}
          {!complete && (
            <Button
              size="sm"
              variant={translated ? "outline" : "default"}
              className="pointer-events-auto shadow-pop"
              onClick={() => onTranslate(r.pdf)}
              tabIndex={-1}
            >
              {translateLabel}
            </Button>
          )}
        </div>
      )}
      {onSelect && canOpen && (
        <Checkbox
          aria-label={`Chọn ${doc.title}`}
          checked={selected}
          onCheckedChange={(on) => onSelect(r.pdf, on)}
          className={cn(
            "absolute top-1 left-2 z-3 shadow-pop",
            !selecting && "opacity-0 group-hover/book:opacity-100 focus-visible:opacity-100",
          )}
        />
      )}
      <div className="-mr-1.5 flex min-h-7 items-center gap-2">
        <StatusDot tone={doc.tone} label={doc.label} />
        <DropdownMenu>
          <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={`Thao tác với ${doc.title}`} />}>
            <EllipsisVertical />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-52">
            {actions.map((a) => (
              <DropdownMenuItem key={a.label} variant={a.destructive ? "destructive" : "default"} onClick={a.run}>
                {a.label}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </li>
  );
}
