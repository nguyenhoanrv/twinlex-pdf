import { cn } from "cn";
import { Languages } from "lucide-react";
import type { PDFDocumentProxy } from "pdfjs-dist";
import { useEffect, useMemo, useRef, useState } from "react";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger } from "@/components/ui/context-menu";
import { covers } from "../../library/doc-cover";
import { emptySet, has, type PageSet, parseSpec } from "../../pdf/page-set";
import type { Reader } from "../../pdf/reader";
import { useAppState } from "../../state/store";
import type { Highlight, HighlightColor } from "../../translate/sidecar";
import { HIGHLIGHT_META } from "../floating/highlight-colors";
import { useReaderSnapshot } from "../use-reader";
import { pageThumbs, type Thumb, type ThumbLoader } from "./page-thumbs";
import { PanelBody, PanelHead, PanelNote } from "./panel";
import { VirtualList } from "./virtual-list";

/** Per-page marks: highlight colors, edits not yet rebuilt, rejected edits, items to check. */
export interface PageFlags {
  colors: HighlightColor[];
  highlights: number;
  edited: boolean;
  rejected: boolean;
  check: boolean;
}

export interface PageMarks {
  highlights: readonly Highlight[];
  editedPages: ReadonlySet<number>;
  rejectedPages: ReadonlySet<number>;
  checkPages: ReadonlySet<number>;
}

const COLOR_ORDER = HIGHLIGHT_META.map((m) => m.color);
const DOT: Record<HighlightColor, string> = Object.fromEntries(HIGHLIGHT_META.map((m) => [m.color, m.swatch])) as Record<
  HighlightColor,
  string
>;

/** Marks of page `page` (colors in the fixed order of the four colors). */
export function flagsOf(marks: PageMarks, page: number): PageFlags {
  const here = marks.highlights.filter((h) => h.page === page);
  const colors = COLOR_ORDER.filter((c) => here.some((h) => h.color === c));
  return {
    colors,
    highlights: here.length,
    edited: marks.editedPages.has(page),
    rejected: marks.rejectedPages.has(page),
    check: marks.checkPages.has(page),
  };
}

function labelOf(page: number, f: PageFlags): string {
  return [
    `Trang ${page}`,
    f.check ? "cần kiểm tra" : "",
    f.highlights ? `${f.highlights} highlight` : "",
    f.edited ? "có chỗ sửa chưa dựng lại" : "",
    f.rejected ? "có chỗ sửa bị từ chối" : "",
  ]
    .filter(Boolean)
    .join(", ");
}

interface Props {
  reader: Reader | null;
  /** Pane to render from: the left pane (original) or the right pane (translation). */
  side: "left" | "right";
  marks: PageMarks;
  loader?: ThumbLoader;
  /** Opens the Translate dialog with just this page chosen (right-click on a thumbnail); missing: no menu. */
  onTranslatePage?(page: number): void;
}

/** Pages tab: a thumbnail grid of the selected pane, with page numbers and marks; click to go to the page, right-click (or Shift+F10) to translate it. */
export function PagesTab({ reader, side, marks, loader = pageThumbs, onTranslatePage }: Props) {
  const snap = useReaderSnapshot(reader);
  const { doc, translation } = useAppState();
  const pane = reader ? (side === "right" && reader.right.doc ? reader.right : reader.left) : null;
  const pdf = pane?.doc ?? null;
  // page 1 of the original is the Library cover (reuse it when already rendered)
  const cover = pane === reader?.left && doc ? covers.peek(doc.path) : undefined;
  const coverUrl = cover?.status === "ok" ? cover.url : undefined;
  const pages = useMemo(() => Array.from({ length: pdf?.numPages ?? 0 }, (_, i) => i + 1), [pdf]);
  const anyHighlight = marks.highlights.length > 0;
  const anyFlag = marks.editedPages.size > 0 || marks.rejectedPages.size > 0 || marks.checkPages.size > 0;
  const translated = useMemo<PageSet>(() => {
    if (!translation || !pdf) return emptySet;
    try {
      return parseSpec(translation.result.pages ?? null, pdf.numPages);
    } catch {
      return emptySet;
    }
  }, [translation, pdf]);
  // One menu for the whole grid: the page is the thumbnail the menu was opened on; the gap between thumbnails opens nothing.
  const [menuPage, setMenuPage] = useState<number | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const onMenuOpenChange = (open: boolean, details: { event?: Event }) => {
    if (open) {
      const target = details.event?.target;
      const page = target instanceof Element ? Number(target.closest<HTMLElement>("[data-page]")?.dataset.page) : NaN;
      if (!Number.isInteger(page) || page < 1) return;
      setMenuPage(page);
    }
    setMenuOpen(open);
  };

  return (
    <>
      <PanelHead title="Các trang" />
      <PanelBody>
        {!pdf && <PanelNote>Mở một tài liệu để xem các trang.</PanelNote>}
        {pdf && (anyHighlight || anyFlag) && (
          <div className="mb-2 flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground" role="group" aria-label="Chú giải">
            {anyHighlight &&
              HIGHLIGHT_META.map((m) => (
                <span key={m.color} className="inline-flex items-center gap-1.5">
                  <i className={cn("size-2 rounded-full ring-1 ring-foreground/20", m.swatch)} />
                  {m.meaning}
                </span>
              ))}
            {marks.checkPages.size > 0 && (
              <span className="inline-flex items-center gap-1.5">
                <i className="size-2 rounded-full bg-warning" />
                Cần kiểm tra
              </span>
            )}
            {marks.editedPages.size > 0 && <span>đã sửa: chưa dựng lại</span>}
            {marks.rejectedPages.size > 0 && <span>bị từ chối: chỗ sửa bị lõi từ chối</span>}
          </div>
        )}
        {pdf && (
          <ContextMenu disabled={!onTranslatePage} open={menuOpen} onOpenChange={onMenuOpenChange}>
            <ContextMenuTrigger render={<div />}>
              <div className="pt-1">
                <VirtualList items={pages} keyOf={(n) => n} label="Các trang" estimate={200} gap={12} columns={2}>
                  {(n) => (
                    <PageThumb
                      doc={pdf}
                      page={n}
                      loader={loader}
                      preset={n === 1 ? coverUrl : undefined}
                      current={n === snap.page}
                      flags={flagsOf(marks, n)}
                      onGo={() => {
                        reader?.goToPage(n);
                        reader?.overlay.flashPage(n);
                      }}
                    />
                  )}
                </VirtualList>
              </div>
            </ContextMenuTrigger>
            <ContextMenuContent>
              {menuPage !== null && (
                <ContextMenuItem onClick={() => onTranslatePage?.(menuPage)}>
                  <Languages />
                  {has(translated, menuPage) ? "Dịch lại trang này…" : "Dịch trang này…"}
                </ContextMenuItem>
              )}
            </ContextMenuContent>
          </ContextMenu>
        )}
      </PanelBody>
    </>
  );
}

interface ThumbProps {
  doc: PDFDocumentProxy;
  page: number;
  loader: ThumbLoader;
  /** A ready-made image (the Library cover). */
  preset: string | undefined;
  current: boolean;
  flags: PageFlags;
  onGo(): void;
}

function PageThumb({ doc, page, loader, preset, current, flags, onGo }: ThumbProps) {
  const [thumb, setThumb] = useState<Thumb | undefined>(() => preset ?? loader.peek(doc, page));
  const ref = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    setThumb(preset ?? loader.peek(doc, page));
  }, [doc, page, loader, preset]);

  // lazy rendering: only when the cell is about to enter the viewport
  const loaded = thumb !== undefined;
  useEffect(() => {
    if (loaded) return;
    let alive = true;
    const start = () => void loader.load(doc, page).then((t) => alive && setThumb(t));
    const el = ref.current;
    if (!el || typeof IntersectionObserver === "undefined") {
      start();
      return () => {
        alive = false;
      };
    }
    const io = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting)) return;
        io.disconnect();
        start();
      },
      { rootMargin: "300px" },
    );
    io.observe(el);
    return () => {
      alive = false;
      io.disconnect();
    };
  }, [doc, page, loader, loaded]);

  return (
    <button
      ref={ref}
      type="button"
      className={cn(
        "grid w-full gap-1.5 rounded-lg p-1.5 text-xs font-semibold text-muted-foreground tabular-nums hover:bg-sidebar-accent hover:text-foreground",
        current && "bg-background text-primary shadow-sm",
      )}
      aria-current={current ? "page" : undefined}
      aria-label={labelOf(page, flags)}
      data-page={page}
      onClick={onGo}
    >
      <span
        className={cn("relative block aspect-[8.5/11] overflow-hidden rounded-[2px] bg-paper shadow-sm", current && "ring-2 ring-primary")}
      >
        {thumb ? (
          <img src={thumb} alt="" className="size-full object-cover object-top" draggable={false} />
        ) : (
          <span className="block size-full bg-muted" aria-hidden />
        )}
        {(flags.check || flags.colors.length > 0) && (
          <span className="absolute right-1 bottom-1 flex gap-0.5" aria-hidden>
            {flags.check && <i className="size-1.5 rounded-full bg-warning ring-[1.5px] ring-paper" data-dot="check" />}
            {flags.colors.map((c) => (
              <i key={c} className={cn("size-1.5 rounded-full ring-[1.5px] ring-paper", DOT[c])} data-dot={c} />
            ))}
          </span>
        )}
        {flags.rejected ? (
          <span className="absolute bottom-1 left-1 rounded-[3px] bg-destructive/15 px-1 text-[9px] leading-snug font-bold text-destructive">
            bị từ chối
          </span>
        ) : flags.edited ? (
          <span className="absolute bottom-1 left-1 rounded-[3px] bg-primary/15 px-1 text-[9px] leading-snug font-bold text-primary">
            đã sửa
          </span>
        ) : null}
      </span>
      <span>{page}</span>
    </button>
  );
}
