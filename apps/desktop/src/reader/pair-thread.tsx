import { useEffect, useState } from "react";
import { type PairThreadShape, pairThread } from "../pdf/pair-geometry";
import type { Reader } from "../pdf/reader";

/**
 * A thread between the linked paragraph (under the pointer, or clicked) and its translation, over the reading area. Only with both
 * panes shown and both paragraphs in view; redrawn once per frame while scrolling.
 */
export function PairThread({ reader, area }: { reader: Reader | null; area: HTMLElement | null }) {
  const [shape, setShape] = useState<PairThreadShape | null>(null);
  useEffect(() => {
    if (!reader || !area) return;
    let frame = 0;
    const draw = () => {
      const id = reader.overlay.linked();
      if (!id) return setShape(null);
      const origin = area.getBoundingClientRect();
      setShape(
        pairThread(
          { src: reader.overlay.screenBox(id, "src"), dst: reader.overlay.screenBox(id, "dst") },
          { src: reader.left.container.getBoundingClientRect(), dst: reader.right.container.getBoundingClientRect() },
          { x: origin.left, y: origin.top },
        ),
      );
    };
    const schedule = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(draw);
    };
    const off = reader.overlay.onLinkChange(schedule);
    area.addEventListener("scroll", schedule, true);
    const resize = typeof ResizeObserver === "function" ? new ResizeObserver(schedule) : null;
    resize?.observe(area);
    const zoomed = [reader.left.eventBus, reader.right.eventBus];
    for (const bus of zoomed) bus.on("pagerendered", schedule);
    schedule();
    return () => {
      cancelAnimationFrame(frame);
      off();
      area.removeEventListener("scroll", schedule, true);
      resize?.disconnect();
      for (const bus of zoomed) bus.off("pagerendered", schedule);
      setShape(null);
    };
  }, [reader, area]);

  if (!shape) return null;
  return (
    <svg className="pointer-events-none absolute inset-0 z-10 size-full overflow-hidden text-primary" aria-hidden="true" data-pair-thread>
      <path d={shape.d} fill="none" stroke="currentColor" strokeWidth={1.5} opacity={0.7} />
      <circle cx={shape.a.x} cy={shape.a.y} r={3.5} fill="currentColor" />
      <circle cx={shape.b.x} cy={shape.b.y} r={3.5} fill="currentColor" />
    </svg>
  );
}
