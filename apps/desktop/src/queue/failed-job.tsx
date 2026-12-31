// A job that stopped: what happened, how far it got, and the ways on.
import { X } from "lucide-react";
import { ErrorPanel } from "@/components/shared/error-panel";
import { Button } from "@/components/ui/button";
import { jobCost } from "../library/library-model";
import type { LogSnapshot } from "../shell/log-dialog";
import type { QueueJob } from "../state/queue";
import { explainError, modelsUsed, pagesDone, STEPS } from "./job-view";
import { ResumeActions } from "./resume-actions";

export function FailedJob({
  job,
  title,
  settingsModel,
  onRetry,
  onDismiss,
  onSettings,
  onShowLog,
}: {
  job: QueueJob;
  title: string;
  /** Model chosen in Settings now (a job stopped at a limit can go on with it). */
  settingsModel: string;
  onRetry(id: string, model?: string): void;
  onDismiss(id: string): void;
  onSettings(): void;
  onShowLog(snapshot: LogSnapshot): void;
}) {
  const why = explainError(job);
  const pages = pagesDone(job);
  const step = job.stage && job.stage !== "prepare" ? STEPS.findIndex((s) => s.stage === job.stage) + 1 : null;
  const sub = [
    step ? `Dừng ở bước ${step}/3` : job.stage ? "Dừng khi đang tải phần cần cho lần dịch đầu" : "Dừng trước khi lõi chạy",
    pages ? `đã dịch ${pages.done}/${pages.total} trang` : null,
    jobCost(job),
  ]
    .filter(Boolean)
    .join(" · ");
  const models = modelsUsed(job);
  const hasLog = !!job.error && (job.error.tail.length > 0 || job.error.logPath !== null);
  return (
    <li data-phase={job.phase} className="grid gap-3">
      <div className="flex items-start gap-4">
        <div className="min-w-0 flex-1">
          <p className="font-heading text-[22px] leading-snug font-semibold break-words">{title}</p>
          <p className="text-sm text-muted-foreground">{sub}</p>
          {models.length > 0 && <p className="text-xs break-words text-muted-foreground">Model đã dùng: {models.join(", ")}</p>}
        </div>
        <Button variant="ghost" size="icon-sm" onClick={() => onDismiss(job.id)} aria-label={`Bỏ thẻ lỗi của ${title}`}>
          <X />
        </Button>
      </div>
      <ErrorPanel
        tone={job.phase === "cancelled" ? "info" : "danger"}
        title={`${why.title}.`}
        actions={
          <>
            <ResumeActions job={job} settingsModel={settingsModel} onRetry={onRetry} />
            {why.fix !== "retry" && (
              <Button variant="outline" size="sm" onClick={onSettings}>
                {why.fix === "limit" ? "Đổi model…" : "Mở Cài đặt"}
              </Button>
            )}
            {hasLog && (
              <Button variant="ghost" size="sm" onClick={() => onShowLog({ tail: job.error!.tail, logPath: job.error!.logPath })}>
                Xem nhật ký
              </Button>
            )}
          </>
        }
      >
        <p>{why.hint}</p>
        {job.phase === "error" && job.error?.message ? <p className="text-muted-foreground">Lõi báo: {job.error.message}</p> : null}
      </ErrorPanel>
    </li>
  );
}
