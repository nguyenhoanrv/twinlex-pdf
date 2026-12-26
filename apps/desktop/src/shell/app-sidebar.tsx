// The navigation column of every screen but the Reader: full width, icons only at ≤1024px, a bar at the bottom at ≤760px.
import { cn } from "cn";
import { BookOpen, ChartColumn, Keyboard, Layers, type LucideIcon, PenLine, Plus, Search, Settings, TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { keyHint } from "@/lib/platform";
import { UpdateButton } from "../update/update-button";
import { DragStrip } from "./window-chrome";

/** The screens reached from the sidebar. */
export type View = "library" | "notes" | "queue" | "stats";

const ITEMS: readonly { view: View; label: string; icon: LucideIcon }[] = [
  { view: "library", label: "Thư viện", icon: BookOpen },
  { view: "notes", label: "Sổ tay", icon: PenLine },
  { view: "queue", label: "Hàng đợi", icon: Layers },
  { view: "stats", label: "Thống kê", icon: ChartColumn },
];

export function Logo({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 28 28" aria-hidden="true" className={cn("size-7 flex-none", className)}>
      <rect x="3" y="3" width="14" height="18" rx="2" fill="none" stroke="currentColor" strokeWidth="1.75" />
      <rect x="10" y="7" width="15" height="18" rx="2" className="fill-primary" />
      <path d="M14 13h7M14 17h7M14 21h4" fill="none" className="stroke-primary-foreground" strokeWidth="1.75" strokeLinecap="round" />
    </svg>
  );
}

/** Text that the icon-only column hides. */
const LABEL = "max-[1024px]:hidden";
const ROW = "justify-start max-[1024px]:size-11 max-[1024px]:justify-center max-[1024px]:px-0";

export function AppSidebar({
  view,
  counts,
  issues,
  windowButtons,
  narrow,
  onNavigate,
  onOpen,
  onSearch,
  onIssues,
  onSettings,
  onShortcuts,
  mini,
}: {
  view: View;
  /** Small number after a navigation item. */
  counts?: Partial<Record<View, number>>;
  /** Documents that need the user. */
  issues: number;
  /** macOS window buttons sit on this column. */
  windowButtons: boolean;
  /** The bar at the bottom of a narrow window. */
  narrow: boolean;
  onNavigate(view: View): void;
  onOpen(): void;
  onSearch(): void;
  onIssues(): void;
  onSettings(): void;
  onShortcuts(): void;
  /** The running translation, above the footer. */
  mini?: ReactNode;
}) {
  return (
    <aside
      aria-label="Điều hướng"
      className={cn(
        "flex w-59 flex-none flex-col gap-4 overflow-y-auto bg-sidebar px-3 pt-4 pb-3 text-sidebar-foreground",
        "max-[1024px]:items-center max-[1024px]:px-2",
        windowButtons && "pt-2 max-[1024px]:w-20",
        !windowButtons && "max-[1024px]:w-16",
        "max-[760px]:order-2 max-[760px]:w-full max-[760px]:flex-row max-[760px]:justify-around max-[760px]:gap-2 max-[760px]:overflow-visible max-[760px]:p-1.5",
      )}
    >
      {windowButtons && <DragStrip className="-mb-2 max-[760px]:hidden" />}
      <div
        data-tauri-drag-region={windowButtons || undefined}
        className="flex items-center gap-2 px-2 py-1 font-heading text-[17px] font-semibold max-[760px]:hidden"
      >
        <Logo />
        <span className={LABEL}>Twinlex PDF</span>
      </div>
      {!narrow && (
        <Button
          onClick={onOpen}
          aria-label="Mở PDF"
          title={`Mở PDF (${keyHint(["⌘", "O"])})`}
          className="max-[1024px]:size-11 max-[1024px]:px-0"
        >
          <Plus />
          <span className={LABEL}>Mở PDF</span>
        </Button>
      )}
      {!narrow && (
        <Button
          variant="outline"
          onClick={onSearch}
          aria-label="Tìm và chạy lệnh"
          title={`Tìm nhanh (${keyHint(["⌘", "K"])})`}
          className="justify-start text-muted-foreground max-[1024px]:size-11 max-[1024px]:justify-center max-[1024px]:px-0"
        >
          <Search />
          <span className={cn("flex-1 text-left", LABEL)}>Tìm nhanh</span>
          <Kbd className={LABEL}>{keyHint(["⌘", "K"])}</Kbd>
        </Button>
      )}
      <nav aria-label="Màn hình" className="grid gap-0.5 max-[760px]:flex max-[760px]:gap-2">
        {ITEMS.map(({ view: id, label, icon: Icon }) => (
          <Button
            key={id}
            variant="nav"
            onClick={() => onNavigate(id)}
            aria-label={label}
            aria-current={view === id ? "page" : undefined}
            title={label}
            className={ROW}
          >
            <Icon />
            <span className={cn("flex-1 text-left", LABEL)}>{label}</span>
            {!!counts?.[id] && <span className={cn("font-mono text-xs text-muted-foreground", LABEL)}>{counts[id]}</span>}
          </Button>
        ))}
      </nav>
      {issues > 0 && (
        <Button
          variant="nav"
          onClick={onIssues}
          className={cn(ROW, "text-destructive hover:text-destructive max-[760px]:hidden")}
          aria-label={`${issues} bài cần xử lý`}
          title={`${issues} bài cần xử lý`}
        >
          <TriangleAlert />
          <span className={LABEL}>{issues} bài cần xử lý</span>
        </Button>
      )}
      {mini}
      <div className="mt-auto flex flex-wrap items-center gap-1 max-[1024px]:flex-col max-[760px]:mt-0 max-[760px]:flex-row">
        {narrow && (
          <Button variant="nav" size="icon" onClick={onOpen} aria-label="Mở PDF" title="Mở PDF" className="size-11">
            <Plus />
          </Button>
        )}
        <UpdateButton className="w-full max-[1024px]:w-11" />
        <Button
          variant="nav"
          onClick={onSettings}
          aria-label="Cài đặt"
          title={`Cài đặt (${keyHint(["⌘", ","])})`}
          className={cn(ROW, "flex-1 max-[1024px]:flex-none")}
        >
          <Settings />
          <span className={LABEL}>Cài đặt</span>
        </Button>
        <Button variant="ghost" size="icon" onClick={onShortcuts} aria-label="Phím tắt" title="Phím tắt" className="max-[760px]:hidden">
          <Keyboard />
        </Button>
      </div>
    </aside>
  );
}
