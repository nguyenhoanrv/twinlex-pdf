import { useVirtualizer } from "@tanstack/react-virtual";
import { type ReactNode, useCallback, useLayoutEffect, useRef, useState } from "react";
import { PANEL_BODY } from "./panel";

interface Props<T> {
  items: readonly T[];
  keyOf(item: T): string | number;
  children(item: T): ReactNode;
  label: string;
  /** Expected height of a row (px) before it is measured. */
  estimate: number;
  /** Space between rows and between columns (px). */
  gap: number;
  columns?: number;
}

/** Rows kept above and below the visible part: scrolling and moving with Tab always meet a row that already exists. */
const OVERSCAN = 4;

/**
 * A list inside a `PanelBody` that only builds the rows near the visible part: a book has hundreds of pages and highlights, and building all
 * of them froze the app for more than a second. Rows may have different heights; they are measured once shown.
 */
export function VirtualList<T>({ items, keyOf, children, label, estimate, gap, columns = 1 }: Props<T>) {
  const list = useRef<HTMLDivElement>(null);
  const [margin, setMargin] = useState(0);
  const body = useCallback(() => list.current?.closest<HTMLElement>(`[${PANEL_BODY}]`) ?? null, []);
  const virtualizer = useVirtualizer({
    count: Math.ceil(items.length / columns),
    getScrollElement: body,
    estimateSize: () => estimate,
    getItemKey: (row) => keyOf(items[row * columns]!),
    gap,
    overscan: OVERSCAN,
    scrollMargin: margin,
    useFlushSync: false,
  });

  // whatever stands above the list in the panel (filters, the export form) moves it down; every such change renders the tab again
  useLayoutEffect(() => {
    const scroller = body();
    if (!scroller || !list.current) return;
    setMargin(Math.round(list.current.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop));
  });

  return (
    <div ref={list} role="list" aria-label={label} className="relative w-full" style={{ height: virtualizer.getTotalSize() }}>
      {virtualizer.getVirtualItems().map((row) => (
        <div
          key={row.key}
          ref={virtualizer.measureElement}
          data-index={row.index}
          role="presentation"
          className="absolute top-0 left-0 grid w-full"
          style={{
            transform: `translateY(${row.start - margin}px)`,
            gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
            columnGap: gap,
          }}
        >
          {items.slice(row.index * columns, (row.index + 1) * columns).map((item, i) => (
            <div key={keyOf(item)} role="listitem" aria-setsize={items.length} aria-posinset={row.index * columns + i + 1}>
              {children(item)}
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}
