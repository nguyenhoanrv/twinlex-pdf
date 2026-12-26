// The job being translated: its first page with a light passing over it (it is running, not "on this line"), the percentage, the three
// steps, time and cost, and the pages below.
import { cn } from "cn";
import { Check, Circle, CircleDot, SkipForward } from "lucide-react";
import { useEffect, useState } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { type CoverLoader, WIDE_WIDTH } from "../library/doc-cover";
import { formatUsd } from "../library/library-model";
import type { LogSnapshot } from "../shell/log-dialog";
import type { QueueJob } from "../state/queue";
import { planOf, planText } from "../translate/plans";
import {
  elapsedSeconds,
  formatDuration,
  isFinishing,
  jobPages,
  modelsUsed,
  overallPercent,
  pagesDone,
  runningLine,
  type StepView,
  stepViews,
} from "./job-view";
import { PageFilm } from "./page-film";

/** The first Stop click only changes the label; a second click within this time actually stops. */
export const STOP_ARM_MS = 3000;

const KIND: Record<QueueJob["kind"], string> = { translate: "", rebuild: "Dựng lại · ", append: "Dịch thêm · " };

const ICON = { done: Check, active: CircleDot, skip: SkipForward, todo: Circle } as const;

function Step({ step }: { step: StepView }) {
  const Icon = ICON[step.state];
  const note = step.state === "skip" ? " · bỏ qua" : step.state === "active" ? ` · ${Math.round(step.percent)}%` : "";
  return (
    <li
      data-state={step.state}
      className={cn(
        "grid grid-cols-[1.25rem_1fr] items-center gap-2.5 text-muted-foreground",
        step.state === "active" && "font-semibold text-foreground",
      )}
    >
      <Icon
        aria-hidden="true"
        className={cn("size-4.5", step.state === "done" && "text-success", step.state === "active" && "text-primary")}
      />
      <span>
        {step.label}
        {note}
      </span>
    </li>
  );
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="text-right font-[550] break-words tabular-nums">{children}</dd>
    </>
  );
}

export function RunningJob({
  job,
  title,
  numPages,
  now,
  loader,
  onOpen,
  onStop,
  onShowLog,
}: {
  job: QueueJob;
  title: string;
  /** Pages of the original, when known. */
  numPages: number | null;
  now: number;
  loader: CoverLoader;
  onOpen(pdf: string): void;
  onStop(id: string): void;
  onShowLog(snapshot: LogSnapshot): void;
}) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const timer = setTimeout(() => setArmed(false), STOP_ARM_MS);
    return () => clearTimeout(timer);
  }, [armed]);

  const line = runningLine(job);
  const ran = elapsedSeconds(job, now);
  const percent = overallPercent(job, now);
  const done = pagesDone(job);
  const total = numPages ?? jobPages(job) ?? 0;
  const models = modelsUsed(job);
  const finishing = isFinishing(job);
  const counted = job.kind !== "rebuild" && job.stage === "translate" && !finishing && done;
  const steps = stepViews(job).filter((s) => job.kind !== "rebuild" || s.stage === "translate");
  const estimate = job.estimate?.usd ?? null;
  return (
    <section aria-label={`Đang dịch ${title}`} className="grid gap-6">
      <header className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
        <h1 className="line-clamp-2 min-w-0 flex-1 basis-80 font-heading text-4xl leading-tight font-semibold tracking-tight break-words max-[760px]:text-3xl">
          {KIND[job.kind]}
          {title}
        </h1>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="destructive"
            disabled={job.phase === "cancelling"}
            onClick={() => {
              if (!armed) return setArmed(true);
              setArmed(false);
              onStop(job.id);
            }}
          >
            {armed ? "Bấm lần nữa để dừng" : "Dừng dịch"}
          </Button>
          <Button onClick={() => onOpen(job.pdf)}>Đọc bản gốc</Button>
        </div>
      </header>
      <div className="grid grid-cols-[minmax(0,1fr)_20rem] items-center gap-10 max-[1024px]:grid-cols-1 max-[1024px]:gap-6">
        <div className="grid justify-items-center rounded-lg bg-muted p-6">
          <div className="relative w-[min(100%,calc((100dvh-24rem)*0.707),32rem)] min-w-55 overflow-hidden filter-(--page-dim)">
            <CoverImage pdf={job.pdf} width={WIDE_WIDTH} title={title} loader={loader} contain />
            {job.phase === "running" && !finishing && (
              <span aria-hidden="true" className="page-scan pointer-events-none absolute inset-0 motion-reduce:hidden">
                <i className="absolute inset-x-0 bottom-0 h-16 border-b-2 border-primary bg-linear-to-t from-primary/20 to-transparent" />
              </span>
            )}
          </div>
        </div>
        <div className="grid min-w-0 gap-7">
          <div>
            <p className="font-heading text-6xl leading-none font-semibold tracking-tight tabular-nums">
              {percent === null ? "…" : Math.round(percent)}
              {percent !== null && <span className="text-2xl font-medium tracking-normal text-muted-foreground">%</span>}
            </p>
            <p className="mt-2" role="status">
              {line.text}
              {counted ? ` · khoảng ${done.done}/${done.total} trang` : ""}
            </p>
            <Progress value={percent} aria-label={`Tiến độ ${title}`} className="progress-busy mt-3" />
          </div>
          <ol className="grid gap-3">
            {steps.map((step) => (
              <Step key={step.stage} step={step} />
            ))}
          </ol>
          <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-2">
            <Row label="Đã chạy">{ran === null ? "—" : formatDuration(ran)}</Row>
            <Row label="Còn khoảng">{line.left !== null ? formatDuration(line.left) : finishing ? "sắp xong" : "chưa đủ số liệu"}</Row>
            <Row label="Chi phí">
              {planOf(job.options.model)
                ? `theo ${planText(job.options.model)}`
                : `${formatUsd(job.costUsd)}${estimate !== null ? ` trên khoảng ${formatUsd(estimate)}` : ""}`}
            </Row>
            <Row label="Model">{job.options.model ?? "mặc định"}</Row>
            {models.length > 0 && <Row label="Model đã dùng">{models.join(", ")}</Row>}
          </dl>
          <p className="text-[13px] text-muted-foreground">
            Bản dịch hiện ra khi chạy xong cả lượt.{" "}
            <Button variant="link" className="h-auto p-0 text-[13px]" onClick={() => onShowLog({ tail: job.stderr, logPath: null })}>
              Xem nhật ký
            </Button>
          </p>
        </div>
      </div>
      {total > 0 && <PageFilm job={job} total={total} done={done?.done ?? 0} loader={loader} />}
    </section>
  );
}
