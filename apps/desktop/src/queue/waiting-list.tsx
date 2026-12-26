import { X } from "lucide-react";
import { CoverImage } from "@/components/shared/book-cover";
import { Section } from "@/components/shared/section";
import { Button } from "@/components/ui/button";
import type { CoverLoader } from "../library/doc-cover";
import type { QueueJob } from "../state/queue";
import { jobPages } from "./job-view";

export function WaitingList({
  jobs,
  titleOf,
  loader,
  onUnqueue,
}: {
  jobs: readonly QueueJob[];
  titleOf(pdf: string): string;
  loader: CoverLoader;
  onUnqueue(id: string): void;
}) {
  return (
    <Section title="Đang chờ">
      <ul className="mt-3" aria-label="Đang chờ dịch">
        {jobs.map((job, i) => {
          const pages = jobPages(job);
          const title = titleOf(job.pdf);
          const what = job.kind === "rebuild" ? "Dựng lại" : job.kind === "append" ? "Dịch thêm" : null;
          return (
            <li key={job.id} className="grid grid-cols-[3.5rem_minmax(0,1fr)_auto] items-center gap-4 border-t py-3">
              <CoverImage pdf={job.pdf} title={title} loader={loader} small className="filter-(--page-dim)" />
              <div className="min-w-0">
                <p className="truncate font-heading text-base font-semibold">{title}</p>
                <p className="text-sm break-words text-muted-foreground">
                  {[`Thứ ${i + 1} trong hàng đợi`, what, pages ? `${pages} trang` : null, job.options.model].filter(Boolean).join(" · ")}
                </p>
              </div>
              <Button variant="ghost" size="icon" onClick={() => onUnqueue(job.id)} aria-label={`Bỏ ${title} khỏi hàng đợi`}>
                <X />
              </Button>
            </li>
          );
        })}
      </ul>
    </Section>
  );
}
