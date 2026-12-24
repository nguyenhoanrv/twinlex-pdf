// Buttons of a stopped job, shared by its card in the Library and the empty translation pane: go on, see what is left of the plan, go on with the
// model chosen in Settings since. Nothing switches model by itself: that button only appears after the user changed it.
import { openUrl } from "@tauri-apps/plugin-opener";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import type { QueueJob } from "../state/queue";
import { planOf } from "../translate/plans";
import { explainError, nextModel } from "./job-view";

interface Props {
  job: QueueJob;
  /** Model chosen in Settings now. */
  settingsModel: string;
  onRetry(id: string, model?: string): void;
}

export function ResumeActions({ job, settingsModel, onRetry }: Props) {
  const why = explainError(job);
  const usageUrl = why.fix === "limit" ? planOf(job.options.model)?.usageUrl : undefined;
  const next = nextModel(job, settingsModel);
  return (
    <>
      {usageUrl && (
        <Button size="sm" onClick={() => openUrl(usageUrl).catch((error) => console.warn("Không mở được trình duyệt:", error))}>
          Quản lý mức dùng
        </Button>
      )}
      <Button size="sm" variant={usageUrl || next ? "outline" : "default"} onClick={() => onRetry(job.id)}>
        <RefreshCw data-icon="inline-start" />
        {why.resume ? "Dịch tiếp" : "Thử lại"}
      </Button>
      {next && (
        <Button
          size="sm"
          variant={usageUrl ? "outline" : "default"}
          className="h-auto min-h-7 whitespace-normal"
          onClick={() => onRetry(job.id, next)}
        >
          {`Dịch tiếp bằng ${next}`}
        </Button>
      )}
    </>
  );
}
