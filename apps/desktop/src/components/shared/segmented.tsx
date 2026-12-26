import { cn } from "cn";
import type { ReactNode } from "react";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";

export interface SegmentedItem<T extends string> {
  value: T;
  label: ReactNode;
  /** A small number after the label. */
  count?: number;
  disabled?: boolean;
}

/** One of several, always exactly one: pressing the chosen item again keeps it. */
export function Segmented<T extends string>({
  label,
  value,
  items,
  onChange,
  className,
  stretch = false,
}: {
  /** Accessible name of the group. */
  label: string;
  value: T;
  items: readonly SegmentedItem<T>[];
  onChange(value: T): void;
  className?: string;
  /** Items share the whole width. */
  stretch?: boolean;
}) {
  return (
    <ToggleGroup
      aria-label={label}
      value={[value]}
      onValueChange={(next: unknown[]) => {
        if (typeof next[0] === "string") onChange(next[0] as T);
      }}
      variant="segmented"
      size="sm"
      spacing={0.5}
      className={cn("max-w-full overflow-x-auto rounded-md bg-muted p-0.5 inset-ring inset-ring-border", stretch && "w-full", className)}
    >
      {items.map((item) => (
        <ToggleGroupItem
          key={item.value}
          value={item.value}
          disabled={item.disabled}
          className={cn("rounded-sm! px-3", stretch && "flex-1")}
        >
          {item.label}
          {item.count !== undefined && <span className="ml-0.5 font-mono text-xs text-muted-foreground">{item.count}</span>}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}
