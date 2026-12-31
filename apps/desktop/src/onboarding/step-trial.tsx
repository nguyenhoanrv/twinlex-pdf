import { Languages } from "lucide-react";
import { useEffect, useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Progress, ProgressLabel, ProgressValue } from "@/components/ui/progress";
import { estimateCost, estimateTime, modelInUse } from "../dialogs/translate-parts";
import { formatUsd } from "../library/library-model";
import { explainError, preparingLine } from "../queue/job-view";
import type { AppState } from "../state/store";
import { STAGE_LABELS } from "../translate/client";
import { planOf } from "../translate/plans";
import type { Trial } from "./use-trial";
import { Heading, Lead } from "./welcome-text";

interface Props {
  state: Pick<AppState, "settings" | "envCheck">;
  trial: Trial;
  /** The core reported a price for the model at the check step; null when unknown. */
  priceKnown: boolean | null;
  /** The setup is complete: a trial can start. */
  ready: boolean;
  onStop(jobId: string): void;
  onChangeAi(): void;
  onOpenOwn(): void;
  onReadSample(): void;
}

/** Step 2: page 1 of the sample paper, translated only when "Dịch thử" is pressed. */
export function StepTrial({ state, trial, priceKnown, ready, onStop, onChangeAi, onOpenOwn, onReadSample }: Props) {
  const { job, busy, guess } = trial;
  const model = modelInUse(state.settings, state.envCheck);
  // stopping takes two presses: the pages already paid for stay, the rest is lost
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const timer = setTimeout(() => setArmed(false), 3000);
    return () => clearTimeout(timer);
  }, [armed]);

  if (trial.mono) {
    const plan = planOf(job?.options.model ?? model);
    const cost = plan ? `, dùng gói ${plan.name}` : job?.costUsd != null ? `, chi phí ${formatUsd(job.costUsd)}` : "";
    return (
      <>
        <Heading>Trang đầu đã sang tiếng Việt</Heading>
        <Lead>{job && `Dịch bằng ${job.options.model ?? "model mặc định của lõi"}${cost}. `}Giờ bạn mở PDF của mình được rồi.</Lead>
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="lg" onClick={onOpenOwn}>
            Mở PDF của bạn
          </Button>
          <Button type="button" size="lg" variant="outline" onClick={onReadSample}>
            Đọc bài mẫu
          </Button>
        </div>
      </>
    );
  }

  const head = <Heading>Dịch thử một trang</Heading>;
  const preparing = job && preparingLine(job);
  if (job && busy)
    return (
      <>
        {head}
        <Lead>Bản dịch sẽ hiện ngay trên trang bên cạnh khi xong.</Lead>
        <Progress value={job.phase === "running" && !preparing ? Math.min(100, Math.max(0, job.percent)) : null}>
          <ProgressLabel>
            {job.phase === "waiting"
              ? "Đang chờ tới lượt trong hàng đợi"
              : preparing
                ? preparing
                : job.stage
                  ? STAGE_LABELS[job.stage]
                  : "Đang khởi động lõi"}
          </ProgressLabel>
          <ProgressValue />
        </Progress>
        <div>
          <Button
            type="button"
            size="lg"
            variant="outline"
            disabled={job.phase === "cancelling"}
            onClick={() => (armed ? onStop(job.id) : setArmed(true))}
          >
            {armed ? "Bấm lần nữa để dừng" : "Dừng dịch"}
          </Button>
        </div>
      </>
    );

  const failed = job?.phase === "error" ? explainError(job) : null;
  const plan = guess?.plan;
  const cost = plan
    ? `dùng gói ${plan}`
    : priceKnown === false
      ? "không biết giá model này"
      : guess
        ? `${estimateCost(guess.usd)}${guess.rough ? " (ước tính thô)" : ""}`
        : "…";

  return (
    <>
      {head}
      <Lead>Xem chất lượng trên trang đầu của bài mẫu trước khi dịch PDF của bạn.</Lead>
      {job?.phase === "cancelled" && (
        <Alert>
          <AlertTitle>Đã dừng dịch thử</AlertTitle>
          <AlertDescription>Bấm Dịch lại khi bạn sẵn sàng.</AlertDescription>
        </Alert>
      )}
      {failed && (
        <Alert variant="destructive">
          <AlertTitle>{failed.title}</AlertTitle>
          <AlertDescription>{failed.hint}</AlertDescription>
        </Alert>
      )}
      {trial.error && (
        <Alert variant="destructive">
          <AlertDescription>{trial.error}</AlertDescription>
        </Alert>
      )}
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm" aria-label="Ước tính của trang 1">
        <dt className="text-muted-foreground">Model</dt>
        <dd className="font-mono break-all">{model ?? "mặc định của lõi"}</dd>
        <dt className="text-muted-foreground">Chi phí trang 1</dt>
        <dd data-testid="trial-cost">{cost}</dd>
        <dt className="text-muted-foreground">Thời gian</dt>
        <dd>{guess ? estimateTime(guess.seconds) : "…"}</dd>
      </dl>
      <div className="flex flex-wrap gap-2">
        <Button type="button" size="lg" disabled={!guess || !ready} onClick={trial.start}>
          <Languages />
          {job ? "Dịch lại" : "Dịch thử"}
        </Button>
        <Button type="button" size="lg" variant="outline" onClick={onChangeAi}>
          Đổi AI
        </Button>
      </div>
    </>
  );
}
