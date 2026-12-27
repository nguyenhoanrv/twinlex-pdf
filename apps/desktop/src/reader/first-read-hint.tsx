import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import type { ParagraphMap } from "../pdf/parmap";
import type { Reader } from "../pdf/reader";

export const HINT_KEY = "twinlex.coach";
/** Only a paragraph long enough to be an obvious target. */
const MIN_CHARS = 90;
/** Room the hint needs under (or over) its paragraph, px. */
const HINT_HEIGHT = 130;
const HINT_WIDTH = 300;

function seen(): boolean {
  try {
    return localStorage.getItem(HINT_KEY) === "1";
  } catch {
    return true;
  }
}

interface Props {
  reader: Reader | null;
  area: HTMLElement | null;
  map: ParagraphMap | null;
  /** The translation pane is on screen. */
  visible: boolean;
  /** A paragraph was clicked: the reader has found out, the hint is not needed any more. */
  used: boolean;
}

/** Shown once: points at a paragraph in view on the translated side and says that it can be clicked. */
export function FirstReadHint({ reader, area, map, visible, used }: Props) {
  const [done, setDone] = useState(seen);
  const [at, setAt] = useState<{ left: number; top: number } | null>(null);

  const finish = () => {
    setDone(true);
    try {
      localStorage.setItem(HINT_KEY, "1");
    } catch {
      // without storage the hint comes back next time
    }
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: `finish` only sets state and storage
  useEffect(() => {
    if (used && !done) finish();
  }, [used, done]);

  useEffect(() => {
    if (done || !reader || !area || !map || !visible) return;
    let frame = 0;
    let chosen: string | null = null;
    /** Where the hint goes for this paragraph; null when the paragraph is not comfortably in view. */
    const spot = (id: string) => {
      const box = reader.overlay.screenBox(id, "dst");
      if (!box) return null;
      const view = reader.right.container.getBoundingClientRect();
      const origin = area.getBoundingClientRect();
      if (box.top < view.top + 20 || box.bottom > view.bottom - 20) return null;
      const under = box.bottom + HINT_HEIGHT < view.bottom;
      if (!under && box.top - HINT_HEIGHT < view.top) return null;
      const left = Math.max(view.left + 8, Math.min(box.left, view.right - HINT_WIDTH - 8));
      return { left: left - origin.left, top: (under ? box.bottom + 8 : box.top - HINT_HEIGHT) - origin.top };
    };
    const place = () => {
      let position = chosen ? spot(chosen) : null;
      if (!position) {
        for (const p of map.onPage(reader.getSnapshot().page)) {
          if (p.dst_text.length < MIN_CHARS) continue;
          position = spot(p.id);
          if (position) {
            chosen = p.id;
            break;
          }
        }
      }
      reader.overlay.setHint(position ? chosen : null);
      setAt(position);
    };
    const schedule = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(place);
    };
    area.addEventListener("scroll", schedule, true);
    const resize = typeof ResizeObserver === "function" ? new ResizeObserver(schedule) : null;
    resize?.observe(area);
    reader.right.eventBus.on("pagerendered", schedule);
    schedule();
    return () => {
      cancelAnimationFrame(frame);
      area.removeEventListener("scroll", schedule, true);
      resize?.disconnect();
      reader.right.eventBus.off("pagerendered", schedule);
      reader.overlay.setHint(null);
      setAt(null);
    };
  }, [done, reader, area, map, visible]);

  if (done || !at) return null;
  return (
    <div
      role="note"
      className="pt-ui absolute z-20 flex flex-col items-start gap-2 rounded-xl bg-popover p-3 text-sm text-popover-foreground shadow-lg ring-1 ring-foreground/10"
      style={{ left: at.left, top: at.top, width: HINT_WIDTH }}
    >
      <p>
        <b className="block font-semibold">Bấm vào một đoạn bất kỳ</b>
        để đánh dấu, ghi chú, hỏi AI hoặc sửa bản dịch.
      </p>
      <Button size="sm" onClick={finish}>
        Đã hiểu
      </Button>
    </div>
  );
}
