import type { ReactNode } from "react";
import { useEffect, useRef } from "react";

/** Heading of a step; it takes the focus when the step appears, so a screen reader reads the new step. */
export function Heading({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => ref.current?.focus({ preventScroll: true }), []);
  return (
    <h1
      ref={ref}
      tabIndex={-1}
      className="font-serif text-[clamp(30px,2.9vw,40px)] leading-[1.16] font-semibold tracking-tight text-balance outline-none"
    >
      {children}
    </h1>
  );
}

export function Lead({ children }: { children: ReactNode }) {
  return <p className="-mt-2 text-base leading-relaxed text-pretty text-muted-foreground">{children}</p>;
}
