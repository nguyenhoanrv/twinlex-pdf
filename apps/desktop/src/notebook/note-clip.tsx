import { cn } from "cn";
import { useEffect, useState } from "react";
import { type CoverLoader, WIDE_WIDTH } from "../library/doc-cover";
import type { Box, HighlightColor } from "../translate/sidecar";

const TINT: Record<HighlightColor, string> = { yellow: "bg-hl-yellow", blue: "bg-hl-blue", red: "bg-hl-red", green: "bg-hl-green" };

/** The part of the page around `rects`, padded a little, in page fractions. */
export function clipBox(rects: readonly Box[]): Box | null {
  if (!rects.length) return null;
  const pad = 0.012;
  const clamp = (v: number) => Math.max(0, Math.min(1, v));
  const box: Box = [
    clamp(Math.min(...rects.map((r) => r[0])) - pad),
    clamp(Math.min(...rects.map((r) => r[1])) - pad),
    clamp(Math.max(...rects.map((r) => r[2])) + pad),
    clamp(Math.max(...rects.map((r) => r[3])) + pad),
  ];
  return box[2] > box[0] && box[3] > box[1] ? box : null;
}

/** A cut of the page where the highlight is. Shows nothing when the file or the position is missing: the text of the note stays. */
export function NoteClip({
  pdf,
  page,
  rects,
  color,
  loader,
  className,
}: {
  pdf: string;
  page: number;
  rects: readonly Box[];
  color: HighlightColor;
  loader: CoverLoader;
  className?: string;
}) {
  const [url, setUrl] = useState<string | null>(null);
  const [size, setSize] = useState<{ w: number; h: number } | null>(null);
  const box = clipBox(rects);
  useEffect(() => {
    let alive = true;
    void loader.load(pdf, page, WIDE_WIDTH).then((c) => alive && c.status === "ok" && setUrl(c.url));
    return () => {
      alive = false;
    };
  }, [pdf, page, loader]);

  if (!box || !url) return null;
  const [x0, y0, x1, y1] = box;
  const w = x1 - x0;
  const h = y1 - y0;
  return (
    <div
      aria-hidden="true"
      className={cn("relative overflow-hidden rounded-[2px] bg-paper shadow-cover", !size && "invisible", className)}
      style={size ? { aspectRatio: `${w * size.w} / ${h * size.h}` } : undefined}
    >
      <img
        src={url}
        alt=""
        draggable={false}
        onLoad={(e) => setSize({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
        className="absolute max-w-none"
        style={{ width: `${100 / w}%`, left: `${(-x0 / w) * 100}%`, top: `${(-y0 / h) * 100}%` }}
      />
      <span className={cn("absolute inset-0 opacity-40 mix-blend-multiply", TINT[color])} />
    </div>
  );
}
