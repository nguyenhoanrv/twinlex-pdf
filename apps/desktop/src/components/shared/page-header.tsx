import type { ReactNode } from "react";

/** Title row of a screen; `children` sit at the other end. */
export function PageHeader({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <header className="mb-6 flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
      <h1 className="font-heading text-4xl leading-tight font-semibold tracking-tight max-[760px]:text-3xl">{title}</h1>
      {children}
    </header>
  );
}
