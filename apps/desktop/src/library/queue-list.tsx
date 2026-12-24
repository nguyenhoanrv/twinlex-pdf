import { useEffect, useState } from "react";
import { isActivePhase, type QueueJob } from "../state/queue";
import { QueueItem, type QueueItemActions } from "./queue-item";

interface Props extends QueueItemActions {
  jobs: readonly QueueJob[];
  titleOf(pdf: string): string;
  settingsModel: string;
}

/** Clock for elapsed and remaining time: ticks only while a job is running. */
function useNow(ticking: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [ticking]);
  return now;
}

/** The "Đang dịch" section: running jobs, queued jobs and error cards; finished jobs leave the list (toast "Đã dịch xong"). */
export function QueueList({ jobs, titleOf, ...actions }: Props) {
  const shown = jobs.filter((j) => j.phase !== "done");
  const now = useNow(shown.some((j) => isActivePhase(j.phase)));
  if (!shown.length) return null;
  let waiting = 0;
  return (
    <section aria-labelledby="queue-h" className="min-w-0">
      <h2 id="queue-h" className="mb-2 flex items-baseline gap-2 text-[15px] font-semibold">
        Đang dịch<span className="font-medium text-muted-foreground">{shown.length}</span>
      </h2>
      <ul className="grid gap-0.5 rounded-lg bg-muted p-1" aria-label="Hàng đợi dịch">
        {shown.map((job) => (
          <QueueItem
            key={job.id}
            job={job}
            title={titleOf(job.pdf)}
            position={job.phase === "waiting" ? ++waiting : 0}
            now={now}
            {...actions}
          />
        ))}
      </ul>
    </section>
  );
}
