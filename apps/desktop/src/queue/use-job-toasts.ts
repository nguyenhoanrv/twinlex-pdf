import { useEffect, useRef } from "react";
import { docTitle, formatUsd } from "../library/library-model";
import type { Controller } from "../state/controller";
import { isFinishedPhase, type QueueJob } from "../state/queue";
import { costText, paragraphSources } from "../state/run-cost";
import { notifyOutside } from "../state/system-notice";
import { toasts as appToasts, type Toasts } from "../state/toasts";
import { baseName } from "../translate/client";
import { explainError } from "./job-view";

const DONE: Record<QueueJob["kind"], string> = { translate: "Đã dịch xong", rebuild: "Đã dựng lại xong", append: "Đã dịch thêm xong" };

/**
 * Queue jobs finishing, once per job (even while in the reader): on success a "Đã dịch xong · X USD" toast with an Open button, and the
 * job leaves the queue; on failure or stop the error card stays in the Library, with an error toast that does not auto-dismiss. Jobs of
 * the open document are already reported by the store (error toast, "Đã dừng…"), so this only reports jobs of other documents.
 */
export function useJobToasts(
  controller: Pick<Controller, "state" | "openPdf" | "removeJob">,
  toasts: Toasts = appToasts,
  notify = notifyOutside,
): void {
  const { state, openPdf, removeJob } = controller;
  const seen = useRef(new Set<string>());
  const latest = useRef(state);
  latest.current = state;

  useEffect(() => {
    const { recents, doc } = latest.current;
    const titleOf = (pdf: string) => {
      const r = recents.find((x) => x.pdf === pdf);
      return r ? docTitle(r) : baseName(pdf);
    };
    for (const job of state.queue.jobs) {
      if (!isFinishedPhase(job.phase) || seen.current.has(job.id)) continue;
      seen.current.add(job.id);
      const title = titleOf(job.pdf);
      if (latest.current.settings.notify && job.phase !== "cancelled")
        void notify(job.phase === "done" ? DONE[job.kind] : "Dịch không thành công", title);
      if (job.phase === "done") {
        // rebuild: summary of segment sources (manual edits, translation memory, LLM calls) from `proxy_stats`
        const sources = job.kind === "rebuild" && job.result ? paragraphSources(job.result) : "";
        toasts.show(`${DONE[job.kind]} · ${job.result?.billing === "plan" ? costText(job.result) : formatUsd(job.costUsd)}`, {
          description: sources ? `${title} · ${sources}` : title,
          action: { label: "Mở", onClick: () => openPdf(job.pdf) },
        });
        removeJob(job.id);
        continue;
      }
      if (doc?.path === job.pdf) continue;
      const why = explainError(job);
      if (job.phase === "cancelled") toasts.show(`Đã dừng dịch “${title}”`, { description: why.hint });
      else toasts.error(`Dịch “${title}” không thành công`, { description: `${why.title}. ${why.hint}` });
    }
  }, [state.queue.jobs, openPdf, removeJob, toasts, notify]);
}
