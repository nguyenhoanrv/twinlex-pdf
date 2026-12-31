import { CircleAlert, FileText, Hourglass, Languages, Loader2 } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { Progress } from "@/components/ui/progress";
import { cn } from "@/lib/utils";
import { explainError, preparingLine, type StepState, stepViews } from "../queue/job-view";
import { ResumeActions } from "../queue/resume-actions";
import type { QueueJob } from "../state/queue";
import { type AppState, docJob } from "../state/store";

/** Translation pane when the document has no translation yet: not translated, translating, queued, or the last run failed. */
export type TranslatedPaneView =
  | { kind: "none" }
  | { kind: "running"; job: QueueJob }
  | { kind: "waiting"; job: QueueJob; position: number }
  | { kind: "error"; job: QueueJob };

/** Translation pane state of the open document; null when a translation exists (the pane shows the translated PDF). */
export function translatedPaneViewOf(state: Pick<AppState, "doc" | "translation" | "queue">): TranslatedPaneView | null {
  const { doc, translation, queue } = state;
  if (!doc || translation) return null;
  const running = docJob(state as AppState);
  if (running && running.kind !== "rebuild") return { kind: "running", job: running };
  const waiting = queue.jobs.filter((j) => j.phase === "waiting");
  const index = waiting.findIndex((j) => j.pdf === doc.path);
  if (index >= 0) return { kind: "waiting", job: waiting[index], position: index + 1 };
  const last = [...queue.jobs].reverse().find((j) => j.pdf === doc.path && j.kind !== "rebuild");
  if (last?.phase === "error") return { kind: "error", job: last };
  return { kind: "none" };
}

interface Props {
  view: TranslatedPaneView;
  /** Model chosen in Settings now (a job stopped at a limit can go on with it). */
  settingsModel: string;
  onTranslate(): void;
  onRetry(id: string, model?: string): void;
  onOpenSettings(): void;
  onShowLog(job: QueueJob): void;
}

const STEP_TEXT: Record<StepState, string> = { done: "xong", active: "đang chạy", skip: "bỏ qua", todo: "chưa tới" };

/** Compact 3-step progress: step name with its status, a thin bar for the running step. */
function Steps({ job }: { job: QueueJob }) {
  const steps = stepViews(job);
  const active = steps.find((s) => s.state === "active");
  const preparing = preparingLine(job);
  return (
    <div className="flex w-full max-w-xs flex-col gap-2 text-left">
      <Progress
        value={active ? Math.round(active.percent) : null}
        aria-label={active ? `${active.label} ${Math.round(active.percent)}%` : (preparing ?? "Đang khởi động lõi dịch")}
      />
      {preparing && <p className="text-xs font-medium">{preparing}</p>}
      <ol className="flex flex-col gap-1 text-xs">
        {steps.map((s, i) => (
          <li
            key={s.stage}
            data-state={s.state}
            className={cn(
              "flex items-center justify-between gap-2 text-muted-foreground",
              s.state === "active" && "font-medium text-foreground",
              s.state === "skip" && "line-through decoration-muted-foreground/50",
            )}
          >
            <span>
              Bước {i + 1}/3: {s.label}
            </span>
            <span className="font-mono tabular-nums">{s.state === "active" ? `${Math.round(s.percent)}%` : STEP_TEXT[s.state]}</span>
          </li>
        ))}
      </ol>
    </div>
  );
}

/** Translation pane content when there is no translation yet. Sync scroll is already disabled in the page bar. */
export function TranslatedPaneState({ view, settingsModel, onTranslate, onRetry, onOpenSettings, onShowLog }: Props) {
  if (view.kind === "error") {
    const why = explainError(view.job);
    return (
      <div className="flex h-full items-center justify-center p-6">
        <Alert variant="destructive" className="max-w-sm" role="alert">
          <CircleAlert />
          <AlertTitle>Dịch bị dừng giữa chừng: {why.title}</AlertTitle>
          <AlertDescription>
            <p>{why.hint}</p>
            {view.job.error?.message && <p className="text-xs break-words text-muted-foreground">{view.job.error.message}</p>}
            <div className="mt-2 flex flex-wrap gap-2">
              <ResumeActions job={view.job} settingsModel={settingsModel} onRetry={onRetry} />
              <Button size="sm" variant="outline" onClick={onOpenSettings}>
                {why.fix === "limit" ? "Đổi model…" : "Mở Cài đặt"}
              </Button>
              {!!view.job.error?.tail.length && (
                <Button size="sm" variant="ghost" onClick={() => onShowLog(view.job)}>
                  Xem nhật ký
                </Button>
              )}
            </div>
          </AlertDescription>
        </Alert>
      </div>
    );
  }
  const content =
    view.kind === "running"
      ? {
          icon: <Loader2 className="animate-spin motion-reduce:animate-none" />,
          title: "Đang dịch tài liệu này",
          text: "Bạn có thể đọc bản gốc trong lúc chờ. Bản dịch tự hiện ở đây khi xong.",
        }
      : view.kind === "waiting"
        ? {
            icon: <Hourglass />,
            title: `Thứ ${view.position} trong hàng đợi`,
            text: "Một tài liệu khác đang dịch. Tài liệu này tự chạy khi tới lượt.",
          }
        : {
            icon: <FileText />,
            title: "Chưa có bản dịch",
            text: "Dịch tài liệu này để đọc bản gốc và bản dịch cạnh nhau. Hộp thoại Dịch cho biết ước tính thời gian và chi phí trước khi chạy.",
          };
  return (
    <div className="flex min-h-full items-center justify-center p-6">
      <Empty className="max-w-sm flex-none rounded-xl bg-popover shadow-lg ring-1 ring-foreground/10">
        <EmptyHeader>
          <EmptyMedia variant="icon">{content.icon}</EmptyMedia>
          <EmptyTitle>{content.title}</EmptyTitle>
          <EmptyDescription>{content.text}</EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          {view.kind === "running" && <Steps job={view.job} />}
          {view.kind === "none" && (
            <Button onClick={onTranslate}>
              <Languages />
              Dịch…
            </Button>
          )}
        </EmptyContent>
      </Empty>
    </div>
  );
}
