// Every page of the running job in a row: translated ones in full, the rest faded. Which page the core is on is not reported, so the
// count is derived from the progress percentage and worded "about".
import { cn } from "cn";
import { useMemo } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import type { CoverLoader } from "../library/doc-cover";
import { has, parseSpec } from "../pdf/page-set";
import type { QueueJob } from "../state/queue";

/** Thumbnails are drawn this wide (device pixels). */
const THUMB_WIDTH = 160;

/** Pages of the original that the job translates, in order. */
export function filmPages(job: Pick<QueueJob, "pages">, total: number): number[] {
  const all = Array.from({ length: total }, (_, i) => i + 1);
  if (!job.pages) return all;
  try {
    const set = parseSpec(job.pages, total);
    return all.filter((page) => has(set, page));
  } catch {
    return all;
  }
}

export function PageFilm({
  job,
  total,
  done,
  loader,
}: {
  job: QueueJob;
  /** Pages of the original. */
  total: number;
  /** Pages of the job translated so far (approximate). */
  done: number;
  loader: CoverLoader;
}) {
  const inJob = useMemo(() => filmPages(job, total), [job, total]);
  const order = useMemo(() => new Map(inJob.map((page, i) => [page, i])), [inJob]);
  const rebuild = job.kind === "rebuild";
  return (
    <ul className="flex gap-2 overflow-x-auto px-1 pt-3 pb-2" aria-hidden="true">
      {Array.from({ length: total }, (_, i) => i + 1).map((page) => {
        const at = order.get(page);
        const state = at === undefined ? "skip" : rebuild || at < done ? "done" : "todo";
        return (
          <li
            key={page}
            data-state={state}
            className="grid max-w-21 min-w-11 flex-[1_0_2.75rem] content-start justify-items-center gap-1.5"
          >
            <span className={cn("w-full filter-(--page-dim)", state === "skip" && "opacity-45")}>
              <span className={cn("block", state === "todo" && "opacity-40 grayscale")}>
                <CoverImage pdf={job.pdf} page={page} width={THUMB_WIDTH} title={String(page)} loader={loader} small contain />
              </span>
            </span>
            <span className="text-xs text-muted-foreground tabular-nums">{page}</span>
          </li>
        );
      })}
    </ul>
  );
}
