import { cn } from "cn";
import type { ReactNode } from "react";

/** A tab's panel header: the tab name and its buttons (Xuất PDF, Xóa lịch sử…). */
export function PanelHead({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="flex h-12 shrink-0 items-center justify-between gap-2 pr-2 pl-4">
      <h2 className="truncate text-sm font-semibold">{title}</h2>
      {children && <div className="flex shrink-0 items-center gap-1">{children}</div>}
    </div>
  );
}

/** Marks the scrolling area of a tab, for a list that needs to follow its scroll position. */
export const PANEL_BODY = "data-panel-body";

/** The tab's scrolling area. */
export function PanelBody({ className, children }: { className?: string; children: ReactNode }) {
  return (
    <div {...{ [PANEL_BODY]: "" }} className={cn("min-h-0 flex-1 overflow-y-auto px-3 pb-4", className)}>
      {children}
    </div>
  );
}

/** A small explanatory note (empty state, hint). */
export function PanelNote({ className, children }: { className?: string; children: ReactNode }) {
  return <p className={cn("px-1 pt-1 text-sm text-muted-foreground", className)}>{children}</p>;
}

/** An item of a two-way switch in the sidebar. The toggle's own "on" color (muted) is the sidebar background, so the chosen side looked the same
    as the other one; it takes the look of the active tab in the rail instead. */
export const SWITCH_ITEM = "flex-1 hover:bg-sidebar-accent aria-pressed:bg-background aria-pressed:text-primary aria-pressed:shadow-sm";
