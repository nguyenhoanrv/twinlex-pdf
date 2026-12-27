import { cn } from "cn";

/** More pages than this share cells, so a thousand-page book stays a few elements. */
export const STRIP_CELLS = 60;

export interface StripCell {
  from: number;
  to: number;
  done: boolean;
  current: boolean;
}

export function stripCells(pages: number, isDone: (page: number) => boolean, current: number | null, max = STRIP_CELLS): StripCell[] {
  const count = Math.min(Math.max(0, Math.floor(pages)), max);
  return Array.from({ length: count }, (_, i) => {
    const from = Math.floor((i * pages) / count) + 1;
    const to = Math.floor(((i + 1) * pages) / count);
    let done = true;
    for (let p = from; p <= to && done; p++) done = isDone(p);
    return { from, to, done, current: current !== null && current >= from && current <= to };
  });
}

/** One tick per page: translated pages in the accent color, the page being read tall and dark. Decoration; say the same in text nearby. */
export function PageStrip({
  pages,
  isDone,
  current = null,
  className,
  onHero = false,
  onPick,
}: {
  pages: number;
  isDone(page: number): boolean;
  current?: number | null;
  className?: string;
  /** On the dark "reading now" block. */
  onHero?: boolean;
  /** Makes each tick clickable (mouse only: the page field does the same for the keyboard). */
  onPick?(page: number): void;
}) {
  const tick = (cell: StripCell) =>
    cn(
      "block min-w-0 rounded-[1px]",
      onHero ? "bg-hero-foreground/25" : "bg-tick",
      cell.done && (onHero ? "bg-hero-accent" : "bg-primary"),
      cell.current && (onHero ? "bg-white" : "bg-foreground"),
    );
  const cells = stripCells(pages, isDone, current);
  return (
    <span
      className={cn("flex items-stretch gap-px", onPick ? "h-8" : "h-1.5", className)}
      // a short document keeps narrow ticks instead of stretching two of them across the bar
      style={onPick ? { maxWidth: `${cells.length}rem` } : undefined}
      aria-hidden="true"
    >
      {cells.map((cell) =>
        onPick ? (
          <button
            key={cell.from}
            type="button"
            tabIndex={-1}
            title={cell.from === cell.to ? `Trang ${cell.from}` : `Trang ${cell.from}–${cell.to}`}
            className="group/tick grid min-w-0 flex-1 cursor-pointer items-center"
            onClick={() => onPick(cell.from)}
          >
            <i className={cn(tick(cell), "h-2.5 transition-transform group-hover/tick:scale-y-160", cell.current && "scale-y-180")} />
          </button>
        ) : (
          <i key={cell.from} className={cn(tick(cell), "flex-1", cell.current && "scale-y-160")} />
        ),
      )}
    </span>
  );
}
