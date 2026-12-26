import { PageHeader } from "@/components/shared/page-header";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { covers as appCovers, type CoverLoader } from "../library/doc-cover";
import { docTitle } from "../library/library-model";
import type { LogSnapshot } from "../shell/log-dialog";
import type { Controller } from "../state/controller";
import { isActivePhase } from "../state/queue";
import { toasts as appToasts, type Toasts } from "../state/toasts";
import { baseName } from "../translate/client";
import { FailedJob } from "./failed-job";
import { RunningJob } from "./running-job";
import { useNow } from "./use-now";
import { WaitingList } from "./waiting-list";

export interface QueueScreenProps {
  controller: Controller;
  onSettings(): void;
  onShowLog(snapshot: LogSnapshot): void;
  /** Goes to the documents that have no translation yet. */
  onPickNew(): void;
  covers?: CoverLoader;
  toasts?: Toasts;
}

/** Queue screen: stopped jobs, the running one, then the waiting ones; finished jobs leave (toast "Đã dịch xong"). */
export function QueueScreen({ controller, onSettings, onShowLog, onPickNew, covers = appCovers, toasts = appToasts }: QueueScreenProps) {
  const { state } = controller;
  const jobs = state.queue.jobs.filter((j) => j.phase !== "done");
  const active = jobs.filter((j) => isActivePhase(j.phase));
  const stopped = jobs.filter((j) => j.phase === "error" || j.phase === "cancelled");
  const waiting = jobs.filter((j) => j.phase === "waiting");
  const now = useNow(active.length > 0);

  const recentOf = (pdf: string) => state.recents.find((r) => r.pdf === pdf);
  const titleOf = (pdf: string) => {
    const r = recentOf(pdf);
    return r ? docTitle(r) : baseName(pdf);
  };
  const unqueue = async (id: string) => {
    const removed = await controller.cancelJob(id);
    if (removed) toasts.show(`Đã bỏ “${titleOf(removed.job.pdf)}” khỏi hàng đợi.`, { undo: () => controller.restoreJob(removed) });
  };
  const dismiss = (id: string) => {
    const removed = controller.removeJob(id);
    if (removed) toasts.show(`Đã bỏ thẻ lỗi của “${titleOf(removed.job.pdf)}”.`, { undo: () => controller.restoreJob(removed) });
  };

  return (
    <main className="h-full overflow-y-auto" aria-label="Hàng đợi">
      <div className="mx-auto grid max-w-[1360px] gap-10 px-10 pt-8 pb-12 *:min-w-0 max-[1024px]:px-6 max-[1024px]:pt-6 max-[760px]:px-4 max-[760px]:pt-4">
        {active.length === 0 && (
          <div className="-mb-10">
            <PageHeader title="Hàng đợi" />
          </div>
        )}
        {stopped.length > 0 && (
          <ul className="grid gap-8" aria-label="Việc đã dừng">
            {stopped.map((job) => (
              <FailedJob
                key={job.id}
                job={job}
                title={titleOf(job.pdf)}
                settingsModel={state.settings.model}
                onRetry={controller.retryJob}
                onDismiss={dismiss}
                onSettings={onSettings}
                onShowLog={onShowLog}
              />
            ))}
          </ul>
        )}
        {active.map((job) => (
          <RunningJob
            key={job.id}
            job={job}
            title={titleOf(job.pdf)}
            numPages={job.numPages ?? recentOf(job.pdf)?.total_pages ?? null}
            now={now}
            loader={covers}
            onOpen={controller.openPdf}
            onStop={(id) => void controller.cancelJob(id)}
            onShowLog={onShowLog}
          />
        ))}
        {waiting.length > 0 && <WaitingList jobs={waiting} titleOf={titleOf} loader={covers} onUnqueue={(id) => void unqueue(id)} />}
        {jobs.length === 0 && (
          <Empty>
            <EmptyHeader>
              <EmptyTitle>Không có bài nào đang dịch</EmptyTitle>
              <EmptyDescription>Chọn bài trong Thư viện rồi bấm Dịch. Bạn đọc được bản gốc trong lúc chờ.</EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button onClick={onPickNew}>Chọn bài chưa dịch</Button>
            </EmptyContent>
          </Empty>
        )}
      </div>
    </main>
  );
}
