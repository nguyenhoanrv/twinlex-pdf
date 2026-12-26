import { cn } from "cn";
import { type ReactNode, useId } from "react";

/** A headed block inside a screen. */
export function Section({
  title,
  hint,
  actions,
  children,
  className,
}: {
  title: string;
  hint?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  const id = useId();
  return (
    <section aria-labelledby={id} className={cn("min-w-0", className)}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id={id} className="font-heading text-2xl leading-tight font-semibold tracking-tight">
          {title}
        </h2>
        {actions}
      </div>
      {hint && <p className="mt-1 text-[13px] text-muted-foreground">{hint}</p>}
      {children}
    </section>
  );
}
