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
}: {
  pages: number;
  isDone(page: number): boolean;
  current?: number | null;
  className?: string;
  /** On the dark "reading now" block. */
  onHero?: boolean;
}) {
  return (
    <span className={cn("flex h-1.5 items-stretch gap-px", className)} aria-hidden="true">
      {stripCells(pages, isDone, current).map((cell) => (
        <i
          key={cell.from}
          className={cn(
            "block min-w-0 flex-1 rounded-[1px]",
            onHero ? "bg-hero-foreground/25" : "bg-tick",
            cell.done && (onHero ? "bg-hero-accent" : "bg-primary"),
            cell.current && cn("scale-y-160", onHero ? "bg-white" : "bg-foreground"),
          )}
        />
      ))}
    </span>
  );
}
