// The running translation, small, in the sidebar of the other screens.

import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { docTitle } from "../library/library-model";
import { overallPercent, runningLine } from "../queue/job-view";
import { useNow } from "../queue/use-now";
import type { QueueJob } from "../state/queue";
import { baseName, type RecentView } from "../translate/client";

export function QueueMini({ job, recent, onOpen }: { job: QueueJob; recent: RecentView | undefined; onOpen(): void }) {
  const now = useNow(true);
  const title = recent ? docTitle(recent) : baseName(job.pdf);
  return (
    <Button
      variant="outline"
      className="grid h-auto w-full gap-2 p-3 text-left whitespace-normal max-[1024px]:hidden"
      onClick={onOpen}
      aria-label={`Xem tiến độ dịch ${title}`}
    >
      <b className="line-clamp-2 font-heading text-sm leading-snug font-semibold break-words">{title}</b>
      <Progress value={overallPercent(job, now)} aria-hidden="true" />
      <small className="line-clamp-2 text-xs font-normal text-muted-foreground">{runningLine(job).text}</small>
    </Button>
  );
}
