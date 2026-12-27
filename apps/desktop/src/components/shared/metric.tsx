import type { ReactNode } from "react";

/** A big number with its name above, inside a `<dl>`. */
export function Metric({ label, value, unit }: { label: string; value: ReactNode; unit?: string }) {
  return (
    <div>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="font-heading text-[clamp(34px,4.4vw,60px)] leading-tight font-semibold tracking-tight whitespace-nowrap">
        {value}
        {unit && <span className="ml-2 text-[0.38em] font-medium tracking-normal text-muted-foreground">{unit}</span>}
      </dd>
    </div>
  );
}
