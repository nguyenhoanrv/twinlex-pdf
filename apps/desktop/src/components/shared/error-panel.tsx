import { cn } from "cn";
import { Info, TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";

/** A problem (or a note) with what to do about it. `tone` "danger" announces itself to screen readers. */
export function ErrorPanel({
  title,
  children,
  actions,
  tone = "danger",
  className,
}: {
  title?: ReactNode;
  children?: ReactNode;
  actions?: ReactNode;
  tone?: "danger" | "info";
  className?: string;
}) {
  const Icon = tone === "danger" ? TriangleAlert : Info;
  return (
    <div
      role={tone === "danger" ? "alert" : "note"}
      className={cn("grid grid-cols-[20px_minmax(0,1fr)] gap-3 rounded-md bg-muted p-4 text-sm", className)}
    >
      <Icon aria-hidden="true" className={cn("size-5", tone === "danger" ? "text-destructive" : "text-primary")} />
      <div className="grid min-w-0 gap-2 break-words">
        {title && <b className={cn("font-semibold", tone === "danger" && "text-destructive")}>{title}</b>}
        {children}
        {actions && <div className="mt-1 flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
    </div>
  );
}
