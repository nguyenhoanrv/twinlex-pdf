import { zodResolver } from "@hookform/resolvers/zod";
import { ChevronLeft, ChevronRight, Link2, Minus, Plus } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Controller, useForm } from "react-hook-form";
import { z } from "zod";
import { PageStrip } from "@/components/shared/page-strip";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Toggle } from "@/components/ui/toggle";
import { keyHint } from "@/lib/platform";
import type { Reader } from "../pdf/reader";
import { useReaderSnapshot } from "../reader/use-reader";

/** How long after scrolling stops the page bar reappears. */
export const PAGE_BAR_IDLE_MS = 1000;
/** Hovering this strip at the bottom of the reading area brings the page bar back. */
const REVEAL_ZONE_PX = 110;

/** Page number field: an integer from 1 to the left pane's page count. */
const pageSchema = (pages: number) =>
  z.object({
    page: z.string().superRefine((value, ctx) => {
      const n = Number(value.trim());
      if (!value.trim() || !Number.isInteger(n) || n < 1 || n > pages)
        ctx.addIssue({ code: "custom", message: `Nhập số từ 1 đến ${pages}` });
    }),
  });

/** Go to page: synced with the current page (`values`), Enter jumps, leaving the field reverts to the current page. */
function PageJump({ reader, page, pages }: { reader: Reader | null; page: number; pages: number }) {
  const schema = useMemo(() => pageSchema(pages), [pages]);
  const current = String(page);
  const { control, handleSubmit, reset } = useForm<{ page: string }>({
    resolver: zodResolver(schema),
    values: { page: current },
    resetOptions: { keepDirtyValues: true },
  });
  return (
    <form
      className="flex items-center gap-1.5"
      onSubmit={handleSubmit(
        (v) => reader?.goToPage(Number(v.page)),
        () => reset({ page: current }),
      )}
    >
      <Controller
        name="page"
        control={control}
        render={({ field, fieldState }) => (
          <Input
            inputMode="numeric"
            className="h-8 w-12 px-1 text-center font-mono tabular-nums"
            aria-label="Số trang"
            title={fieldState.error?.message}
            aria-invalid={fieldState.invalid}
            {...field}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                reset({ page: current });
                e.currentTarget.blur();
              }
            }}
            onBlur={() => {
              field.onBlur();
              reset({ page: current });
            }}
          />
        )}
      />
      <span className="font-mono text-[13px] text-muted-foreground tabular-nums">/ {pages}</span>
    </form>
  );
}

/**
 * Hidden while scrolling in `area`, shown again after `PAGE_BAR_IDLE_MS` without scrolling or when hovering the bottom of the reading
 * area; not hidden while focus is inside the bar. `scroll` does not bubble, so it is listened to in the capture phase.
 */
function useAutoHide(area: HTMLElement | null, bar: React.RefObject<HTMLElement | null>): [hidden: boolean, show: () => void] {
  const [hidden, setHidden] = useState(false);
  const timer = useRef<number>(0);
  const show = () => {
    window.clearTimeout(timer.current);
    setHidden(false);
  };
  useEffect(() => {
    if (!area) return;
    const onScroll = (e: Event) => {
      const el = bar.current;
      if (el && (el.contains(e.target as Node) || el.contains(document.activeElement))) return;
      setHidden(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setHidden(false), PAGE_BAR_IDLE_MS);
    };
    const onMove = (e: MouseEvent) => {
      if (e.clientY > area.getBoundingClientRect().bottom - REVEAL_ZONE_PX) {
        window.clearTimeout(timer.current);
        setHidden(false);
      }
    };
    area.addEventListener("scroll", onScroll, true);
    area.addEventListener("mousemove", onMove);
    return () => {
      area.removeEventListener("scroll", onScroll, true);
      area.removeEventListener("mousemove", onMove);
      window.clearTimeout(timer.current);
    };
  }, [area, bar]);
  return [hidden, show];
}

interface Props {
  reader: Reader | null;
  /** Reading area containing both panes: where scroll and hover are listened to. */
  area: HTMLElement | null;
  /** Two panes exist for synced scrolling (the button is hidden in single-pane mode). */
  canSync: boolean;
  /** The page has a translation: the strip shows which parts of the document are done. */
  isPageDone?(page: number): boolean;
}

/** Floating page bar at the bottom of the reading area: page strip and zoom (both hidden at ≤1024px), previous/next page,
 * page field, synced scrolling. */
export function PageBar({ reader, area, canSync, isPageDone }: Props) {
  const snap = useReaderSnapshot(reader);
  const bar = useRef<HTMLDivElement>(null);
  const [hidden, show] = useAutoHide(area, bar);
  if (snap.pages === 0) return null;
  // Centered by layout (mx-auto w-fit), not left-1/2 + -translate-x-1/2: a translate of half an odd width lands the text on a half pixel,
  // which blurs it on a 1x display. Layout positions are snapped to whole pixels; translate is only used for the hide animation.
  return (
    <div
      ref={bar}
      role="toolbar"
      aria-label="Trang và thu phóng"
      data-hidden={hidden}
      onFocus={show}
      className="pt-ui absolute inset-x-0 bottom-4 z-20 mx-auto flex w-fit items-center gap-1 rounded-xl bg-popover p-1 text-popover-foreground shadow-lg ring-1 ring-foreground/10 transition-[translate,opacity] duration-200 ease-out data-[hidden=true]:pointer-events-none data-[hidden=true]:translate-y-[calc(100%+1rem)] data-[hidden=true]:opacity-0 data-[hidden=true]:ease-in motion-reduce:transition-none"
    >
      {isPageDone && snap.pages > 1 && (
        <PageStrip
          pages={snap.pages}
          isDone={isPageDone}
          current={snap.page}
          onPick={(page) => reader?.goToPage(page)}
          className="mx-2 w-[clamp(7.5rem,18vw,16rem)] max-[1024px]:hidden"
        />
      )}
      <Button
        variant="ghost"
        size="icon-sm"
        onClick={() => reader?.goToPage(snap.page - 1)}
        disabled={snap.page <= 1}
        aria-label="Trang trước"
      >
        <ChevronLeft />
      </Button>
      <PageJump reader={reader} page={snap.page} pages={snap.pages} />
      <Button
        variant="ghost"
        size="icon-sm"
        onClick={() => reader?.goToPage(snap.page + 1)}
        disabled={snap.page >= snap.pages}
        aria-label="Trang sau"
      >
        <ChevronRight />
      </Button>
      <div className="flex items-center gap-1 max-[1024px]:hidden">
        <Separator orientation="vertical" className="mx-0.5 h-5 data-vertical:self-center" />
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={() => reader?.zoomBy(-1)}
          aria-label="Thu nhỏ"
          title={`Thu nhỏ (${keyHint(["⌘", "−"])})`}
        >
          <Minus />
        </Button>
        <Button
          variant="ghost"
          size="sm"
          className="min-w-14 font-mono tabular-nums"
          onClick={() => reader?.setZoom("page-width")}
          title={`Vừa khung (${keyHint(["⌘", "0"])})`}
          aria-label={`Thu phóng ${Math.round(snap.scale * 100)}%. Bấm để vừa khung`}
        >
          {Math.round(snap.scale * 100)}%
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={() => reader?.zoomBy(1)}
          aria-label="Phóng to"
          title={`Phóng to (${keyHint(["⌘", "+"])})`}
        >
          <Plus />
        </Button>
      </div>
      {canSync && (
        <>
          <Separator orientation="vertical" className="mx-0.5 h-5 data-vertical:self-center max-[760px]:hidden" />
          <Toggle
            size="sm"
            pressed={snap.syncOn}
            onPressedChange={(on) => reader?.setSync(on)}
            aria-label="Cuộn đồng bộ hai khung"
            title="Cuộn đồng bộ hai khung"
            className="max-[760px]:hidden"
          >
            <Link2 />
          </Toggle>
        </>
      )}
    </div>
  );
}
