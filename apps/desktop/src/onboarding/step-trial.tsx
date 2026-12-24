import { FileText, Languages } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Progress, ProgressLabel, ProgressValue } from "@/components/ui/progress";
import { estimateCost, estimateTime, modelInUse } from "../dialogs/translate-parts";
import { explainError } from "../library/job-view";
import { formatUsd } from "../library/library-model";
import { type Controller, jobOptionsOf } from "../state/controller";
import { isActivePhase, newJobId, pendingFor } from "../state/queue";
import { baseName, defaultOutDir, STAGE_LABELS } from "../translate/client";
import { estimate as estimateRun } from "../translate/estimate";
import { planOf } from "../translate/plans";
import { errorText, type OnboardingServices } from "./onboarding-services";

/** The trial translation page. */
export const TRIAL_PAGES = "1";

type Doc =
  | { status: "counting"; pdf: string }
  | { status: "ready"; pdf: string; chars: number }
  | { status: "translated"; pdf: string }
  | { status: "error"; pdf: string; message: string };

interface Props {
  controller: Pick<Controller, "state" | "dispatch" | "openPdf" | "cancelJob">;
  services: OnboardingServices;
  /** The core reported a price for the model at the check step; null when unknown. */
  priceKnown: boolean | null;
  /** Trial translation in progress (locks "Vào Thư viện"). */
  onBusy(busy: boolean): void;
  /** Trial done or an already translated document opened: open it and leave the Welcome screen. */
  onOpened(): void;
}

/**
 * Step 3: pick a PDF, see the model and the cost estimate for page 1 (`estimate.ts`); only clicking "Dịch thử" enqueues the page 1
 * translation in the real queue; when done, the document opens. A PDF that already has a translation is not trial-translated (the
 * page 1 translation would replace the existing one).
 */
export function StepTrial({ controller, services, priceKnown, onBusy, onOpened }: Props) {
  const { state, dispatch, openPdf, cancelJob } = controller;
  const [doc, setDoc] = useState<Doc | null>(null);
  const [jobId, setJobId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const job = jobId ? (state.queue.jobs.find((j) => j.id === jobId) ?? null) : null;
  const busy = !!job && (job.phase === "waiting" || isActivePhase(job.phase));
  const model = modelInUse(state.settings, state.envCheck);
  const review = !state.settings.noReview;
  const history = state.runStats?.runs ?? [];

  const choose = async () => {
    setError(null);
    let pdf: string | null;
    try {
      pdf = await services.pickPdf();
    } catch (e) {
      setError(`Không mở được hộp chọn file: ${errorText(e)}`);
      return;
    }
    if (!pdf) return;
    setJobId(null);
    setDoc({ status: "counting", pdf });
    try {
      if (await services.probe(pdf)) return setDoc({ status: "translated", pdf });
      const counted = await services.countPdf(pdf);
      if (counted.numPages < 1) return setDoc({ status: "error", pdf, message: "PDF này không có trang nào." });
      setDoc({ status: "ready", pdf, chars: counted.chars[0] ?? 0 });
    } catch (e) {
      setDoc({ status: "error", pdf, message: `Không đọc được PDF này: ${errorText(e)}` });
    }
  };

  const guess = useMemo(
    () =>
      doc?.status === "ready" ? estimateRun({ pages: [[1, 1]], chars: (p) => (p === 1 ? doc.chars : null), history, model, review }) : null,
    [doc, history, model, review],
  );

  const start = () => {
    if (doc?.status !== "ready" || !guess) return;
    if (pendingFor(state.queue, doc.pdf)) {
      setError("File này đã có trong hàng đợi.");
      return;
    }
    const id = newJobId();
    dispatch({
      type: "queue",
      action: {
        type: "add",
        id,
        pdf: doc.pdf,
        outDir: defaultOutDir(doc.pdf),
        pages: TRIAL_PAGES,
        options: jobOptionsOf(state.settings),
        estimate: guess,
      },
    });
    setError(null);
    setJobId(id);
  };

  const busyRef = useRef(onBusy);
  busyRef.current = onBusy;
  useEffect(() => busyRef.current(busy), [busy]);

  const opened = useRef(false);
  useEffect(() => {
    if (job?.phase !== "done" || opened.current) return;
    opened.current = true;
    openPdf(job.pdf);
    onOpened();
  }, [job, openPdf, onOpened]);

  const cost = guess?.plan
    ? `dùng gói ${guess.plan}`
    : priceKnown === false
      ? "không biết giá model này"
      : guess
        ? `${estimateCost(guess.usd)}${guess.rough ? " (ước tính thô)" : ""}`
        : "…";
  const failed = job && (job.phase === "error" || job.phase === "cancelled") ? explainError(job) : null;

  return (
    <>
      <h2 className="text-lg font-semibold">Dịch thử một trang</h2>
      <p className="text-base leading-relaxed text-muted-foreground">
        Chọn một PDF để dịch trang đầu tiên, xem chất lượng và chi phí trước khi dịch cả bài. Ứng dụng chỉ dịch khi bạn bấm Dịch thử.
      </p>
      {doc ? (
        <div className="flex items-center gap-3 rounded-lg bg-background px-4 py-3 shadow-sm">
          <FileText className="size-5 shrink-0 text-primary" aria-hidden />
          <span className="min-w-0 flex-1 truncate font-medium" title={doc.pdf}>
            {baseName(doc.pdf)}
          </span>
          <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={() => void choose()}>
            Đổi PDF
          </Button>
        </div>
      ) : (
        <div>
          <Button type="button" variant="outline" onClick={() => void choose()}>
            Chọn PDF…
          </Button>
        </div>
      )}
      {doc?.status === "counting" && <p className="text-sm text-muted-foreground">Đang đếm chữ của trang 1 để ước tính…</p>}
      {doc?.status === "error" && (
        <Alert variant="destructive">
          <AlertDescription>{doc.message}</AlertDescription>
        </Alert>
      )}
      {doc?.status === "translated" && (
        <Alert>
          <AlertDescription className="flex flex-col items-start gap-2">
            <span>
              Bài này đã có bản dịch nên không dịch thử (dịch trang 1 sẽ thay bản dịch đang có). Mở bài để đọc, hoặc chọn PDF khác.
            </span>
            <Button
              type="button"
              size="sm"
              onClick={() => {
                openPdf(doc.pdf);
                onOpened();
              }}
            >
              Mở bài
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {doc?.status === "ready" && (
        <dl
          className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 rounded-lg bg-background px-4 py-3 text-sm shadow-sm"
          aria-label="Ước tính của trang 1"
        >
          <dt className="text-muted-foreground">Model</dt>
          <dd className="font-mono break-all">{model ?? "mặc định của lõi"}</dd>
          <dt className="text-muted-foreground">Chi phí trang 1</dt>
          <dd data-testid="trial-cost">{cost}</dd>
          <dt className="text-muted-foreground">Thời gian</dt>
          <dd>{guess ? estimateTime(guess.seconds) : "…"}</dd>
        </dl>
      )}
      {job && busy && (
        <div className="grid gap-2">
          <Progress value={job.phase === "running" ? Math.min(100, Math.max(0, job.percent)) : null}>
            <ProgressLabel>
              {job.phase === "waiting" ? "Đang chờ tới lượt trong hàng đợi" : job.stage ? STAGE_LABELS[job.stage] : "Đang khởi động lõi"}
            </ProgressLabel>
            <ProgressValue />
          </Progress>
          <div className="flex items-center gap-3 text-sm text-muted-foreground">
            <span className="flex-1">
              {!planOf(job.options.model) && job.costUsd !== null ? `Đã tốn ${formatUsd(job.costUsd)}` : job.message}
            </span>
            <Button type="button" variant="outline" size="sm" disabled={job.phase === "cancelling"} onClick={() => void cancelJob(job.id)}>
              Dừng
            </Button>
          </div>
        </div>
      )}
      {failed && (
        <Alert variant="destructive">
          <AlertTitle>{failed.title}</AlertTitle>
          <AlertDescription>{failed.hint}</AlertDescription>
        </Alert>
      )}
      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      {doc?.status === "ready" && !busy && (
        <div>
          <Button type="button" disabled={!guess} onClick={start}>
            <Languages />
            {failed ? "Dịch thử lại" : "Dịch thử"}
          </Button>
        </div>
      )}
    </>
  );
}
