import { type ReactNode, useEffect, useRef, useState } from "react";
import { type Layout, useGroupRef } from "react-resizable-panels";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { cn } from "@/lib/utils";
import type { NarrowPane } from "../shell/title-bar";

/** Original pane share (percent): split evenly by default, draggable within 25–75. */
export const SPLIT_DEFAULT = 50;
export const SPLIT_MIN = 25;
export const SPLIT_MAX = 75;

/** Minimum horizontal swipe (px) to switch panes; on a trackpad the `deltaX` of `wheel` events is accumulated. */
const SWIPE_PX = 60;
const WHEEL_PX = 90;
const WHEEL_LOCK_MS = 600;

const EVEN: Layout = { left: SPLIT_DEFAULT, right: 100 - SPLIT_DEFAULT };

/** Show one side across the reading area ("original only", "translation only"); null means two panes. */
export type Solo = NarrowPane | null;

/** Pressing one side's button or key: if that side is shown alone, return to two panes; otherwise show it alone. */
export const toggleSolo = (current: Solo, side: NarrowPane): Solo => (current === side ? null : side);

interface Props {
  left: ReactNode;
  right: ReactNode;
  /** Narrow window: only one pane (`pane`) is shown; swipe to switch. */
  narrow: boolean;
  pane: NarrowPane;
  /**
   * Show one side alone in a wide window: the other pane and the divider are hidden. The panel group layout does not change (CSS only),
   * so returning to two panes restores the previous ratio. Ignored in a narrow window (already one pane, following `pane`).
   */
  solo?: Solo;
  /** Swipe left (`next`, to the translation) or right (`prev`, back to the original). */
  onSwipe(direction: "next" | "prev"): void;
}

/** A horizontally scrollable pane (zoomed-in page): a horizontal swipe on it scrolls instead of switching panes. */
const pansSideways = (target: EventTarget | null) => {
  const scroller = target instanceof Element ? target.closest("[data-pane-scroll]") : null;
  return !!scroller && scroller.scrollWidth > scroller.clientWidth + 1;
};

/**
 * Two panes split by a draggable divider (`react-resizable-panels`): arrows change it by 5%, Home/End go to the limits, double-click
 * or Enter returns to 50%. Solo view (`solo`) and the narrow window share the same single-pane display: the two panes are stacked
 * (still full width, so PDF.js can lay out pages and sync scrolling), and only the `pane` pane is visible.
 */
export function SplitView({ left, right, narrow, pane, solo = null, onSwipe }: Props) {
  const group = useGroupRef();
  const [leftSize, setLeftSize] = useState(SPLIT_DEFAULT);
  const only: Solo = narrow ? pane : solo;

  const reset = () => group.current?.setLayout(EVEN);

  // Swipe: finger or pen (a mouse drag selects text), and two-finger swipe on a trackpad (`wheel` with `deltaX`).
  const swipeRef = useRef(onSwipe);
  swipeRef.current = onSwipe;
  const groupEl = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = groupEl.current;
    if (!el || !narrow) return;
    let start: { x: number; y: number; id: number } | null = null;
    let acc = 0;
    let lockUntil = 0;
    let resetTimer = 0;
    const fire = (dx: number) => swipeRef.current(dx < 0 ? "next" : "prev");
    const down = (e: PointerEvent) => {
      if (e.pointerType === "mouse" || (e.target instanceof Element && e.target.closest("button, a, input, textarea, .pt-ui"))) return;
      start = { x: e.clientX, y: e.clientY, id: e.pointerId };
    };
    const up = (e: PointerEvent) => {
      if (!start || e.pointerId !== start.id) return;
      const dx = e.clientX - start.x;
      const dy = e.clientY - start.y;
      start = null;
      if (Math.abs(dx) > SWIPE_PX && Math.abs(dx) > Math.abs(dy) * 1.3) fire(dx);
    };
    const cancel = () => (start = null);
    const wheel = (e: WheelEvent) => {
      if (Math.abs(e.deltaX) < Math.abs(e.deltaY) * 1.5 || pansSideways(e.target)) return;
      e.preventDefault();
      if (Date.now() < lockUntil) return;
      acc += e.deltaX;
      window.clearTimeout(resetTimer);
      resetTimer = window.setTimeout(() => (acc = 0), 180);
      if (Math.abs(acc) > WHEEL_PX) {
        // a two-finger swipe to the left gives a positive deltaX: like a finger dragging the page to the left
        fire(-acc);
        lockUntil = Date.now() + WHEEL_LOCK_MS;
        acc = 0;
      }
    };
    el.addEventListener("pointerdown", down);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", cancel);
    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      el.removeEventListener("pointerdown", down);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", cancel);
      el.removeEventListener("wheel", wheel);
      window.clearTimeout(resetTimer);
    };
  }, [narrow]);

  return (
    <div
      ref={groupEl}
      data-single={only !== null || undefined}
      data-pane={only ?? undefined}
      className={cn(
        "absolute inset-0",
        // single pane: the two panes are stacked, the other one is hidden (visibility) but keeps its layout
        "data-single:[&_[data-group]>[data-panel]]:absolute data-single:[&_[data-group]>[data-panel]]:inset-0 data-single:[&_[data-group]>[role=separator]]:hidden",
        "data-[pane=src]:[&_[data-group]>#right]:invisible data-[pane=dst]:[&_[data-group]>#left]:invisible",
      )}
    >
      <ResizablePanelGroup
        orientation="horizontal"
        groupRef={group}
        onLayoutChange={(layout) => setLeftSize(Math.round(layout.left ?? SPLIT_DEFAULT))}
      >
        <ResizablePanel id="left" minSize={`${SPLIT_MIN}%`} maxSize={`${SPLIT_MAX}%`} defaultSize={`${SPLIT_DEFAULT}%`}>
          {left}
        </ResizablePanel>
        <ResizableHandle
          className="pt-ui"
          withHandle
          aria-label="Chia khung bản gốc và bản dịch"
          aria-valuetext={`Bản gốc ${leftSize}%`}
          onDoubleClick={reset}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            reset();
          }}
        />
        <ResizablePanel id="right" minSize={`${SPLIT_MIN}%`} maxSize={`${SPLIT_MAX}%`} defaultSize={`${100 - SPLIT_DEFAULT}%`}>
          {right}
        </ResizablePanel>
      </ResizablePanelGroup>
    </div>
  );
}
