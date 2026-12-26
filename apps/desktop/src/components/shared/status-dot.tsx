import { cn } from "cn";

/** Tone of the status dot: ok green, busy accent color, danger red, none gray. */
export type StatusTone = "ok" | "busy" | "danger" | "none";

const DOT: Record<StatusTone, string> = { ok: "bg-success", busy: "bg-primary", danger: "bg-destructive", none: "bg-line-strong" };
const TEXT: Record<StatusTone, string> = {
  ok: "text-muted-foreground",
  busy: "text-primary",
  danger: "text-destructive",
  none: "text-muted-foreground",
};

/** Status dot with a label. */
export function StatusDot({ tone, label, className }: { tone: StatusTone; label: string; className?: string }) {
  return (
    <span className={cn("flex min-w-0 flex-1 items-center gap-1.5 text-[13px] whitespace-nowrap", TEXT[tone], className)} data-tone={tone}>
      <span aria-hidden="true" className={cn("size-[7px] flex-none rounded-full", DOT[tone])} />
      <span className="truncate" title={label}>
        {label}
      </span>
    </span>
  );
}
