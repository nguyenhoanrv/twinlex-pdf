// The trial of the Welcome screen: page 1 of the sample paper through the real queue. A sample that already has a translation is shown as tried.
import { useEffect, useRef, useState } from "react";
import { modelInUse } from "../dialogs/translate-parts";
import type { Controller } from "../state/controller";
import { jobOptionsOf } from "../state/controller";
import { isActivePhase, newJobId, pendingFor, type QueueJob } from "../state/queue";
import { defaultOutDir } from "../translate/client";
import { type Estimate, estimate } from "../translate/estimate";
import { errorText, type OnboardingServices } from "./onboarding-services";

/** The trial translation page. */
export const TRIAL_PAGES = "1";

export interface Trial {
  /** The sample paper on disk; null while it is being prepared. */
  pdf: string | null;
  /** The translated PDF, once there is one. */
  mono: string | null;
  guess: Estimate | null;
  job: QueueJob | null;
  /** The job waits or runs. */
  busy: boolean;
  error: string | null;
  start(): void;
}

export function useTrial(controller: Pick<Controller, "state" | "dispatch">, services: OnboardingServices, active: boolean): Trial {
  const { state, dispatch } = controller;
  const [sample, setSample] = useState<{ pdf: string; mono: string | null; chars: number } | null>(null);
  const [jobId, setJobId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const job = state.queue.jobs.find((j) => (jobId ? j.id === jobId : j.pdf === sample?.pdf)) ?? null;
  const busy = !!job && (job.phase === "waiting" || isActivePhase(job.phase));
  const finished = job?.phase === "done";

  const loading = useRef(false);
  useEffect(() => {
    if (!active || loading.current || (sample && (sample.mono || !finished))) return;
    loading.current = true;
    (async () => {
      const pdf = await services.samplePdf();
      const probe = await services.probe(pdf);
      if (probe) return setSample({ pdf, mono: probe.mono, chars: 0 });
      const counted = await services.countPdf(pdf);
      setSample({ pdf, mono: null, chars: counted.chars[0] ?? 0 });
    })()
      .catch((e) => setError(`Không chuẩn bị được bài mẫu: ${errorText(e)}`))
      .finally(() => {
        loading.current = false;
      });
  }, [active, finished, sample, services]);

  const guess =
    sample && !sample.mono
      ? estimate({
          pages: [[1, 1]],
          chars: (p) => (p === 1 ? sample.chars : null),
          history: state.runStats?.runs ?? [],
          model: modelInUse(state.settings, state.envCheck),
          review: !state.settings.noReview,
        })
      : null;

  return {
    pdf: sample?.pdf ?? null,
    mono: sample?.mono ?? null,
    guess,
    job,
    busy,
    error,
    start: () => {
      if (!sample || !guess || pendingFor(state.queue, sample.pdf)) return;
      const id = newJobId();
      dispatch({
        type: "queue",
        action: {
          type: "add",
          id,
          pdf: sample.pdf,
          outDir: defaultOutDir(sample.pdf),
          pages: TRIAL_PAGES,
          options: jobOptionsOf(state.settings),
          estimate: guess,
        },
      });
      setError(null);
      setJobId(id);
    },
  };
}
