import { CircleAlert, Hourglass, RefreshCw, Unlink } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverDescription, PopoverHeader, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { Progress } from "@/components/ui/progress";
import type { ParagraphMap } from "../pdf/parmap";
import { isFinishing, preparingLine } from "../queue/job-view";
import type { QueueJob } from "../state/queue";
import { formatDuration, formatUsd } from "../state/run-cost";
import type { AppState } from "../state/store";
import { STAGE_LABELS } from "../translate/client";
import { planOf, planText } from "../translate/plans";

/** Kinds of the title bar status button, in decreasing priority. */
export type StatusView =
  | { kind: "busy"; job: QueueJob }
  | { kind: "queued"; job: QueueJob }
  | { kind: "rejected"; count: number; firstId: string }
  | { kind: "rebuild"; count: number }
  | { kind: "nolink"; reason: string }
  | null;

export interface StatusInput {
  /** Job running on the open document (translate, translate more, or rebuild). */
  job: QueueJob | null;
  /** Job waiting in the queue for the open document. */
  waiting: QueueJob | null;
  /** Edits rejected by the core in the latest run (segment id → reason). */
  rejected: ReadonlyMap<string, string>;
  map: ParagraphMap | null;
  /** Number of edits not yet rebuilt. */
  pending: number;
  /** The new segment map is loading after a rebuild: counts based on the old map may be wrong, so "Dựng lại" is not shown yet. */
  mapLoading: boolean;
  /** Why cross-highlighting is off (the translation has no segment map, or the file is broken); null when on. */
  linkOff?: string | null;
}

/** The two-pane translation has no segment map (core's `paragraph_map_error`, or a broken file): the reason the status button shows. */
export function linkOffReason(state: Pick<AppState, "translation" | "parmap">): string | null {
  const { translation, parmap } = state;
  if (!translation || (parmap.status !== "missing" && parmap.status !== "error")) return null;
  if (parmap.status === "error") return `Không đọc được bản đồ đoạn (paragraphs.json)${parmap.error ? `: ${parmap.error}` : "."}`;
  return translation.result.paragraph_map_error
    ? `Lõi không dựng được bản đồ đoạn: ${translation.result.paragraph_map_error}`
    : "Bản dịch này không có bản đồ đoạn (paragraphs.json).";
}

/** The first rejected segment in the document (by page, then by order in the map). */
function firstRejected(rejected: ReadonlyMap<string, string>, map: ParagraphMap | null): string {
  const ids = [...rejected.keys()];
  const page = (id: string) => map?.byId(id)?.page ?? Number.POSITIVE_INFINITY;
  return ids.reduce((best, id) => (page(id) < page(best) ? id : best), ids[0]);
}

/** Translating or rebuilding this document > rebuild queued > rejected edits > "Dựng lại · N" > cross-highlighting off. */
export function statusOf({ job, waiting, rejected, map, pending, mapLoading, linkOff = null }: StatusInput): StatusView {
  if (job) return { kind: "busy", job };
  if (waiting) return { kind: "queued", job: waiting };
  if (rejected.size) return { kind: "rejected", count: rejected.size, firstId: firstRejected(rejected, map) };
  if (pending > 0 && !mapLoading) return { kind: "rebuild", count: pending };
  if (linkOff) return { kind: "nolink", reason: linkOff };
  return null;
}

const VERB: Record<QueueJob["kind"], string> = { translate: "Đang dịch", append: "Đang dịch thêm", rebuild: "Đang dựng lại" };

/** Step name and percentage; null when the core has not reported any step yet. */
function stageOf(job: QueueJob): { label: string; percent: number | null } {
  if (job.phase === "cancelling") return { label: "Đang dừng…", percent: null };
  if (job.phase !== "running" || !job.stage) return { label: "Đang khởi động lõi dịch…", percent: null };
  const preparing = preparingLine(job);
  if (preparing) return { label: preparing, percent: null };
  return { label: isFinishing(job) ? "Đang hoàn tất" : STAGE_LABELS[job.stage], percent: Math.min(99, Math.round(job.percent)) };
}

function useNow(active: boolean): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!active) return;
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [active]);
  return now;
}

interface Props {
  view: StatusView;
  onStop(): void;
  onUnqueue(id: string): void;
  onShowRejected(id: string): void;
  onRebuild(): void;
  onShowLog(): void;
}

/** Long label (hidden in windows ≤760px) and short number (shown only in windows ≤760px). */
function Label({ long, short }: { long: string; short?: string | number }) {
  return (
    <>
      <span className="max-[760px]:hidden">{long}</span>
      {short !== undefined && <span className="hidden tabular-nums max-[760px]:inline">{short}</span>}
    </>
  );
}

function BusyStatus({ job, onStop, onShowLog }: { job: QueueJob; onStop(): void; onShowLog(): void }) {
  const now = useNow(true);
  const { label, percent } = stageOf(job);
  const verb = VERB[job.kind];
  const summary = percent === null ? `${verb}: ${label}` : `${verb}: ${label} ${percent}%`;
  return (
    <Popover>
      <PopoverTrigger render={<Button variant="secondary" aria-label={`${summary}. Bấm để xem chi tiết`} />}>
        <span className="max-[760px]:hidden">{verb}</span>
        <Progress value={percent} className="progress-busy w-16 max-[760px]:w-10" aria-hidden />
        <span className="font-mono text-xs tabular-nums">{percent === null ? "…" : `${percent}%`}</span>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-80">
        <PopoverHeader>
          <PopoverTitle>{verb}</PopoverTitle>
          <PopoverDescription>
            {label}
            {percent !== null && ` · ${percent}%`}
          </PopoverDescription>
        </PopoverHeader>
        <Progress value={percent} aria-label={summary} className="progress-busy" />
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-[13px]">
          {job.startedAt !== null && (
            <>
              <dt className="text-muted-foreground">Đã chạy</dt>
              <dd className="font-mono tabular-nums">{formatDuration(Math.max(0, (now - job.startedAt) / 1000))}</dd>
            </>
          )}
          {planOf(job.options.model) ? (
            <>
              <dt className="text-muted-foreground">Chi phí</dt>
              <dd>dùng {planText(job.options.model)}</dd>
            </>
          ) : (
            job.costUsd !== null && (
              <>
                <dt className="text-muted-foreground">Đã tốn</dt>
                <dd className="font-mono tabular-nums">≈ {formatUsd(job.costUsd)}</dd>
              </>
            )
          )}
        </dl>
        {job.message && <p className="text-[13px] text-muted-foreground">{job.message}</p>}
        <div className="flex justify-end gap-2">
          <Button variant="outline" size="sm" onClick={onShowLog}>
            Xem nhật ký
          </Button>
          <Button variant="destructive" size="sm" onClick={onStop} disabled={job.phase === "cancelling"}>
            {job.phase === "cancelling" ? "Đang dừng…" : "Dừng"}
          </Button>
        </div>
      </PopoverContent>
    </Popover>
  );
}

function QueuedStatus({ job, onUnqueue }: { job: QueueJob; onUnqueue(id: string): void }) {
  const text = job.kind === "rebuild" ? "Dựng lại đã xếp hàng" : job.kind === "append" ? "Dịch thêm đã xếp hàng" : "Đã xếp hàng dịch";
  return (
    <Popover>
      <PopoverTrigger render={<Button variant="secondary" aria-label={`${text}. Bấm để xem chi tiết`} />}>
        <Hourglass />
        <Label long={text} />
      </PopoverTrigger>
      <PopoverContent align="end" className="w-72">
        <PopoverHeader>
          <PopoverTitle>{text}</PopoverTitle>
          <PopoverDescription>Việc này chạy khi file đang dịch xong. Xem cả hàng đợi trong Thư viện.</PopoverDescription>
        </PopoverHeader>
        <div className="flex justify-end">
          <Button variant="outline" size="sm" onClick={() => onUnqueue(job.id)}>
            Bỏ khỏi hàng đợi
          </Button>
        </div>
      </PopoverContent>
    </Popover>
  );
}

/** Status button of the open document; renders nothing when there is nothing to report. */
export function StatusButton({ view, onStop, onUnqueue, onShowRejected, onRebuild, onShowLog }: Props) {
  if (!view) return null;
  switch (view.kind) {
    case "busy":
      return <BusyStatus job={view.job} onStop={onStop} onShowLog={onShowLog} />;
    case "queued":
      return <QueuedStatus job={view.job} onUnqueue={onUnqueue} />;
    case "rejected": {
      const text = `${view.count} chỗ sửa bị từ chối`;
      return (
        <Button
          variant="ghost"
          className="text-destructive"
          onClick={() => onShowRejected(view.firstId)}
          aria-label={`${text}. Bấm để tới đoạn đầu tiên`}
          title="Lõi dịch không nhận chỗ sửa này. Bấm để tới đoạn đó."
        >
          <CircleAlert />
          <Label long={text} short={view.count} />
        </Button>
      );
    }
    case "nolink":
      return (
        <Popover>
          <PopoverTrigger
            render={<Button variant="ghost" className="text-muted-foreground" aria-label="Làm sáng chéo đang tắt. Bấm để xem lý do" />}
          >
            <Unlink />
            <Label long="Làm sáng chéo đang tắt" />
          </PopoverTrigger>
          <PopoverContent align="end" className="w-80">
            <PopoverHeader>
              <PopoverTitle>Làm sáng chéo đang tắt</PopoverTitle>
              <PopoverDescription>{view.reason}</PopoverDescription>
            </PopoverHeader>
            <p className="text-[13px] text-muted-foreground">
              Bản dịch vẫn đọc được. Highlight, Giải thích và Chat vẫn dùng được; dịch lại để bật làm sáng chéo.
            </p>
          </PopoverContent>
        </Popover>
      );
    case "rebuild": {
      const text = `Dựng lại · ${view.count}`;
      return (
        <Button
          variant="secondary"
          onClick={onRebuild}
          aria-label={`${text} chỗ sửa chưa áp vào PDF`}
          title="Xem lại các chỗ sửa rồi dựng lại PDF dịch; chỉ đoạn chứa thuật ngữ đã sửa mới gọi LLM"
        >
          <RefreshCw />
          <Label long={text} short={view.count} />
        </Button>
      );
    }
  }
}
