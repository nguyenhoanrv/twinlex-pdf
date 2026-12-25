import { cn } from "cn";
import { AlertCircle, Check, ChevronDown, SkipForward, X } from "lucide-react";
import { useEffect, useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Progress } from "@/components/ui/progress";
import type { LogSnapshot } from "../shell/log-dialog";
import type { QueueJob } from "../state/queue";
import { planOf, planText } from "../translate/plans";
import {
  elapsedSeconds,
  explainError,
  formatDuration,
  isFinishing,
  jobPages,
  modelsUsed,
  overallPercent,
  pagesDone,
  remainingSeconds,
  STEPS,
  type StepView,
  stepViews,
} from "./job-view";
import { formatUsd, jobCost } from "./library-model";
import { ResumeActions } from "./resume-actions";

/** The first Stop click only changes the label; a second click within this time actually stops. */
export const STOP_ARM_MS = 3000;

export interface QueueItemActions {
  onOpen(pdf: string): void;
  onStop(id: string): void;
  onUnqueue(id: string): void;
  onRetry(id: string, model?: string): void;
  onDismiss(id: string): void;
  onSettings(): void;
  onShowLog(snapshot: LogSnapshot): void;
}

interface Props extends QueueItemActions {
  job: QueueJob;
  title: string;
  /** Position among queued jobs (from 1). */
  position: number;
  now: number;
  /** Model chosen in Settings now (a job stopped at a limit can go on with it). */
  settingsModel: string;
}

const KIND: Record<QueueJob["kind"], string> = { translate: "", rebuild: "Dựng lại · ", append: "Dịch thêm · " };

function StepCell({ step }: { step: StepView }) {
  const label =
    step.state === "skip"
      ? `${step.label} · bỏ qua`
      : step.state === "active"
        ? `${step.label} · ${Math.round(step.percent)}%`
        : step.label;
  return (
    <div className="grid gap-1.5" data-state={step.state}>
      {step.state === "skip" ? (
        <div
          className="h-1 rounded-full bg-[repeating-linear-gradient(90deg,var(--muted)_0_6px,transparent_6px_10px)]"
          aria-hidden="true"
        />
      ) : (
        <Progress
          value={step.percent}
          aria-hidden="true"
          className={cn(step.state === "done" && "**:data-[slot=progress-indicator]:bg-success")}
        />
      )}
      <span
        className={cn(
          "flex items-center gap-1.5 text-xs font-medium text-muted-foreground",
          step.state === "done" && "text-success",
          step.state === "active" && "font-semibold text-foreground",
        )}
      >
        {step.state === "done" && <Check className="size-3.5" aria-hidden="true" />}
        {step.state === "skip" && <SkipForward className="size-3.5" aria-hidden="true" />}
        {label}
      </span>
    </div>
  );
}

/** Subline of the running job: current step and remaining time. */
function runningLine(job: QueueJob): { text: string; left: number | null } {
  if (job.phase === "starting" || !job.stage) return { text: "Đang khởi động lõi dịch…", left: null };
  if (job.phase === "cancelling") return { text: "Đang dừng…", left: null };
  if (isFinishing(job)) return { text: `Bước 3/3: Đang hoàn tất${job.message ? ` · ${job.message}` : ""}`, left: null };
  const i = STEPS.findIndex((s) => s.stage === job.stage);
  // the translate step has parts of its own (reading the layout, waiting for the AI, writing the PDF)
  const doing = job.stage === "translate" && job.message ? job.message : STEPS[i].label;
  return { text: `Bước ${i + 1}/3: ${doing}`, left: remainingSeconds(job) };
}

function ErrorCard({ job, title, settingsModel, onRetry, onDismiss, onSettings, onShowLog }: Props) {
  const why = explainError(job);
  const pages = pagesDone(job);
  const step = job.stage ? STEPS.findIndex((s) => s.stage === job.stage) + 1 : null;
  const sub = [
    step ? `Dừng ở bước ${step}/3` : "Dừng trước khi lõi chạy",
    pages ? `đã dịch ${pages.done}/${pages.total} trang` : null,
    jobCost(job),
  ]
    .filter(Boolean)
    .join(" · ");
  const models = modelsUsed(job);
  const hasLog = !!job.error && (job.error.tail.length > 0 || job.error.logPath !== null);
  return (
    <li data-phase={job.phase} className="grid gap-2 rounded-[10px] bg-background px-4 py-3 shadow-sm ring-1 ring-destructive/35">
      <div className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-4 max-[760px]:grid-cols-1 max-[760px]:gap-2">
        <div className="min-w-0">
          <p className="truncate text-[15px] font-semibold">
            {KIND[job.kind]}
            {title}
          </p>
          <p className="mt-px text-sm text-muted-foreground">{sub}</p>
          {models.length > 0 && <p className="mt-px text-xs break-words text-muted-foreground">Model đã dùng: {models.join(", ")}</p>}
        </div>
        <div className="flex flex-wrap items-center gap-1">
          {why.fix !== "retry" && (
            <Button variant="ghost" size="sm" onClick={onSettings}>
              {why.fix === "limit" ? "Đổi model…" : "Mở Cài đặt"}
            </Button>
          )}
          {hasLog && (
            <Button variant="ghost" size="sm" onClick={() => onShowLog({ tail: job.error!.tail, logPath: job.error!.logPath })}>
              Xem nhật ký
            </Button>
          )}
          <ResumeActions job={job} settingsModel={settingsModel} onRetry={onRetry} />
          <Button variant="ghost" size="icon-sm" onClick={() => onDismiss(job.id)} aria-label={`Bỏ thẻ lỗi của ${title}`}>
            <X />
          </Button>
        </div>
      </div>
      <Alert variant="destructive" className="border-0 bg-transparent p-0">
        <AlertCircle aria-hidden="true" />
        <AlertTitle>{why.title}.</AlertTitle>
        <AlertDescription className="text-base text-foreground/80">
          {why.hint}
          {job.phase === "error" && job.error?.message ? (
            <span className="mt-1 block text-sm text-muted-foreground">Lõi báo: {job.error.message}</span>
          ) : null}
        </AlertDescription>
      </Alert>
    </li>
  );
}

/** One queue job: queued, running (three expandable steps), or an error card. */
export function QueueItem(props: Props) {
  const { job, title, position, now, onOpen, onStop, onUnqueue } = props;
  const [armed, setArmed] = useState(false);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    if (!armed) return;
    const timer = setTimeout(() => setArmed(false), STOP_ARM_MS);
    return () => clearTimeout(timer);
  }, [armed]);

  if (job.phase === "error" || job.phase === "cancelled") return <ErrorCard {...props} />;

  if (job.phase === "waiting") {
    const pages = jobPages(job);
    return (
      <li
        data-phase="waiting"
        className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-4 rounded-[10px] px-4 py-3 max-[760px]:grid-cols-1 max-[760px]:gap-2"
      >
        <div className="min-w-0">
          <p className="truncate text-[15px] font-semibold">
            {KIND[job.kind]}
            {title}
          </p>
          <p className="mt-px text-sm text-muted-foreground">
            Thứ {position} trong hàng đợi{pages ? ` · ${pages} trang` : ""}
          </p>
        </div>
        <Button variant="ghost" size="sm" onClick={() => onUnqueue(job.id)}>
          Bỏ khỏi hàng đợi
        </Button>
      </li>
    );
  }

  const line = runningLine(job);
  const ran = elapsedSeconds(job, now);
  const percent = overallPercent(job, now);
  const models = modelsUsed(job);
  const stopping = job.phase === "cancelling";
  return (
    <li data-phase="running" className="rounded-[10px] bg-background px-4 py-3 shadow-sm">
      <Collapsible open={open} onOpenChange={setOpen} className="grid gap-2">
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-4 max-[760px]:grid-cols-1 max-[760px]:gap-2">
          <div className="min-w-0">
            <p className="truncate text-[15px] font-semibold max-[760px]:line-clamp-2 max-[760px]:whitespace-normal">
              {KIND[job.kind]}
              {title}
            </p>
            <p className="mt-px text-sm text-muted-foreground" role="status">
              {line.text}
              {line.left !== null && (
                <>
                  {" · còn khoảng "}
                  <b className="font-semibold text-foreground/80 tabular-nums">{formatDuration(line.left)}</b>
                </>
              )}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-1">
            <Button variant="ghost" size="sm" onClick={() => onOpen(job.pdf)}>
              Đọc bản gốc
            </Button>
            <Button
              variant="destructive"
              size="sm"
              disabled={stopping}
              onClick={() => {
                if (!armed) return setArmed(true);
                setArmed(false);
                onStop(job.id);
              }}
            >
              {armed ? "Bấm lần nữa để dừng" : "Dừng dịch"}
            </Button>
            <CollapsibleTrigger render={<Button variant="ghost" size="icon-sm" aria-label={open ? "Ẩn chi tiết" : "Xem chi tiết"} />}>
              <ChevronDown className={cn("transition-transform", open && "rotate-180")} />
            </CollapsibleTrigger>
          </div>
        </div>
        <Progress value={percent} aria-label={`Tiến độ ${title}`} className="progress-busy" />
        <CollapsibleContent className="mt-1 grid gap-3 border-t pt-2">
          <div className="grid grid-cols-3 gap-3 max-[760px]:grid-cols-1">
            {stepViews(job).map((step) => (
              <StepCell key={step.stage} step={step} />
            ))}
          </div>
          <div className="flex flex-wrap gap-x-5 gap-y-2 text-sm text-muted-foreground">
            {ran !== null && (
              <span>
                Đã chạy <b className="font-mono font-semibold text-foreground tabular-nums">{formatDuration(ran)}</b>
              </span>
            )}
            <span>
              {line.left !== null ? (
                <>
                  Còn khoảng <b className="font-mono font-semibold text-foreground tabular-nums">{formatDuration(line.left)}</b>
                </>
              ) : isFinishing(job) ? (
                "Đang hoàn tất"
              ) : (
                "Chưa đủ số liệu để tính thời gian còn lại"
              )}
            </span>
            {planOf(job.options.model) ? (
              <span>Đang dùng {planText(job.options.model)}</span>
            ) : (
              <span>
                Đã tốn <b className="font-mono font-semibold text-foreground tabular-nums">{formatUsd(job.costUsd)}</b>
                {job.estimate && job.estimate.usd !== null ? ` trên khoảng ${formatUsd(job.estimate.usd)}` : ""}
              </span>
            )}
            {models.length > 0 && <span className="break-words">Model đã dùng: {models.join(", ")}</span>}
          </div>
        </CollapsibleContent>
      </Collapsible>
    </li>
  );
}
