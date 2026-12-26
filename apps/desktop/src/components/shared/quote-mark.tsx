import { cn } from "cn";
import type { ReactNode } from "react";
import type { HighlightColor } from "@/translate/sidecar";

const COLOR: Record<HighlightColor, string> = { yellow: "bg-hl-yellow", blue: "bg-hl-blue", red: "bg-hl-red", green: "bg-hl-green" };

/** Text with a highlighter stroke behind it. */
export function QuoteMark({ color, children }: { color: HighlightColor; children: ReactNode }) {
  return <span className={cn("box-decoration-clone px-0.5 py-px", COLOR[color])}>{children}</span>;
}
