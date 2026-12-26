import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useEffect, useRef } from "react";
import { DialogBody, DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { ScrollArea } from "@/components/ui/scroll-area";
import { docJob, useAppState } from "../state/store";
import { defaultOutDir, joinPath } from "../translate/client";

/** Log tail captured at error time (`AppError`), to review after the job has ended. */
export interface LogSnapshot {
  tail: string[];
  logPath: string | null;
}

/** Opens the folder containing the log in Finder (with run.log preselected if present). */
export async function revealLog(logPath: string | null, pdfPath: string | null): Promise<void> {
  const target = logPath ?? (pdfPath ? joinPath(defaultOutDir(pdfPath), "run.log") : null);
  if (target) await revealItemInDir(target);
}

/**
 * Core log: when a job is running on the open document, shows its stderr with live updates; otherwise shows the log tail captured at
 * error time (`snapshot`).
 */
export function LogDialog({ open, snapshot, onClose }: { open: boolean; snapshot: LogSnapshot | null; onClose(): void }) {
  const state = useAppState();
  const job = docJob(state);
  const live = job !== null && job.stderr.length > 0;
  const lines = live ? job.stderr : (snapshot?.tail ?? []);
  const end = useRef<HTMLDivElement>(null);
  // do not return scrollIntoView's result: newer Chrome returns a Promise, which React treats as a cleanup function and crashes
  useEffect(() => {
    if (open) end.current?.scrollIntoView({ block: "end" });
  }, [open, lines.length]);
  const reveal = () => {
    revealLog(live ? null : (snapshot?.logPath ?? null), state.doc?.path ?? null).catch((error) =>
      console.warn("Không mở được thư mục nhật ký:", error),
    );
  };
  return (
    <Dialog open={open} onOpenChange={(next) => next || onClose()}>
      <DialogFrame className="sm:max-w-2xl">
        <DialogTop
          title="Nhật ký lõi dịch"
          description={
            live
              ? "Đang chạy, nhật ký cập nhật trực tiếp."
              : lines.length
                ? `${lines.length} dòng cuối của lần chạy.`
                : "Chưa có dòng nhật ký nào."
          }
        />
        <DialogBody>
          <ScrollArea className="h-72 rounded-md bg-muted">
            <pre className="p-3 font-mono text-xs whitespace-pre-wrap" aria-live={live ? "polite" : undefined}>
              {lines.map((line, i) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: log lines repeat and have no id
                <div key={i}>{line}</div>
              ))}
              <div ref={end} />
            </pre>
          </ScrollArea>
        </DialogBody>
        <DialogBottom>
          <Button variant="outline" onClick={reveal} disabled={!snapshot?.logPath && !state.doc}>
            Mở trong Finder
          </Button>
        </DialogBottom>
      </DialogFrame>
    </Dialog>
  );
}
