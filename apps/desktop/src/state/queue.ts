// Translation queue: a pure state machine (no Tauri calls). The controller reads `nextJob` to run the next job, sends commands to Rust and
// feeds Rust's events (already carrying `job_id`) in here.
//
// - Only one job is active at a time (starting, running, cancelling); Rust enforces this rule too.
// - Normal translation: a file has at most one pending or running job; adding that file again changes nothing (the controller tells the user).
// - "Dựng lại" (rebuild) jumps to the front of the queue: it runs right after the running job, before pending files (after rebuilds that jumped
//   ahead of it). Several pending "Dựng lại" for the same document merge into one, but not into one already running, which read the edits when it
//   started; if a translation job is already pending or running for that document it also
//   merges, because every translation applies the user's edits.
// - "Dịch thêm" (append) carries the page range captured at enqueue time. Meeting a PENDING append job of the same document merges the two page sets into
//   that job; meeting a running job, or a pending normal translation or rebuild, queues the new job after them. "Dựng lại" never merges
//   into an append job (an append does not rebuild old pages): it is queued after the last append job of that document.
// - Each job captures the choices at enqueue time (`options`: model, review pass, cache bypass; `pages`) and the estimate at that time (`estimate`): changing Settings
//   after enqueueing does not change queued jobs. "Thử lại" (`retry`) requeues a job of the same kind with the same choices, but without cache bypass (the core reuses
//   the part already translated by the failed run). "Hoàn tác" (Undo) after removing a pending job (`restore`) puts it back in exactly its old place.
// - Events of a job that is not the active job (old job, unknown job) are ignored.
// - Finished, failed or cancelled jobs stay in the list for the user to see until removed. The queue is not kept after the app quits.
import { parseSpec, toSpec, union } from "../pdf/page-set";
import type { RetranslateMode, Stage, TranslateEvent, TranslateResult } from "../translate/client";
import type { Estimate, EstimateStep } from "../translate/estimate";
import type { SourceChoice } from "../translate/source-lang";

export type JobKind = "translate" | "rebuild" | "append";
export type JobPhase = "waiting" | "starting" | "running" | "cancelling" | "done" | "error" | "cancelled";

export interface JobError {
  message: string;
  logPath: string | null;
  /** The last log lines. */
  tail: string[];
  /** Which failure of model calls ended the run (`auth`, `plan_limit`, `billing`, `gateway`, `network`...), as the core reports it; missing for other errors. */
  code?: string | null;
}

/** User choices captured at enqueue time. */
export interface JobOptions {
  /** Model for both translation and review (`--model`); null leaves it to the core. */
  model: string | null;
  noReview: boolean;
  /** "Dịch lại từ đầu" (`--ignore-cache`); Rust drops this flag for rebuild and append. */
  ignoreCache: boolean;
  /** Source language the user chose at enqueue time; missing means `auto` (the core detects it). Kept across retries. */
  sourceLang?: SourceChoice;
  /** Append jobs: the already translated pages in `pages` are translated again in this mode (`--retranslate`); missing or null: none. */
  retranslate?: RetranslateMode | null;
}

export interface QueueJob {
  id: string;
  pdf: string;
  /** The core's output folder (`<name>-vi/` next to the original, or the folder of the translation being rebuilt). */
  outDir: string;
  kind: JobKind;
  /** Page range captured at enqueue time; null is the whole document (rebuild is always null: the core reuses the pages of the previous run). */
  pages: string | null;
  options: JobOptions;
  /** Models that translated part of this document before it went on with `options.model`, oldest first; missing: none. */
  earlierModels?: string[];
  /** Estimate at enqueue time; null when there is none (e.g. characters not counted yet). */
  estimate: Estimate | null;
  /** Page count of the document at enqueue time (to merge the page ranges of append jobs); null when unknown. */
  numPages: number | null;
  phase: JobPhase;
  stage: Stage | null;
  percent: number;
  message: string;
  startedAt: number | null;
  /** Start time of each stage (ms), from the core's `stage` events. */
  stageStartedAt: Partial<Record<Stage, number>>;
  /** Time spent in `prepare` (downloads): `ms` finished, `since` the start of the one going on. Missing: no download. */
  download?: { ms: number; since: number | null };
  /** Money spent by the run so far (USD), from the events' `cost_usd`, never decreasing; on completion it is `result.cost_usd`. null when the price is unknown. */
  costUsd: number | null;
  stderr: string[];
  /** Terminal event reported by the core (done/error), settled once the process has fully exited. */
  outcome:
    | { kind: "done"; result: TranslateResult }
    | { kind: "error"; message: string; logPath: string | null; code: string | null }
    | null;
  result: TranslateResult | null;
  error: JobError | null;
}

export interface QueueState {
  jobs: QueueJob[];
}

export const emptyQueue: QueueState = { jobs: [] };

/** Fields shared by the enqueue requests. */
interface Enqueue {
  id: string;
  pdf: string;
  outDir: string;
  options: JobOptions;
  earlierModels?: string[];
  estimate?: Estimate | null;
}

export type QueueAction =
  | ({ type: "add"; pages?: string | null } & Enqueue)
  | ({ type: "rebuild" } & Enqueue)
  | ({ type: "append"; pages: string; numPages: number } & Enqueue)
  /** Undo "Bỏ khỏi hàng đợi" (remove from queue): put the removed pending job back in exactly its old position. */
  | { type: "restore"; job: QueueJob; index: number }
  /** Requeue a failed or cancelled job: same kind, same document and choices, no cache bypass. `model`: go on with this model instead (the core
   * keeps what the first model translated when that one ran into a limit). */
  | { type: "retry"; id: string; job: QueueJob; model?: string }
  | { type: "remove"; id: string }
  | { type: "cancel"; id: string }
  | { type: "starting"; id: string; now?: number }
  | { type: "started"; id: string }
  | { type: "start_failed"; id: string; message: string }
  | { type: "event"; id: string; event: TranslateEvent; now?: number }
  | { type: "stderr"; id: string; line: string }
  | { type: "exit"; id: string; code: number | null; cancelled: boolean };

const STDERR_KEPT = 200;
export const TAIL_LINES = 20;
/** Number of finished jobs kept for viewing; beyond that the oldest is dropped. */
export const MAX_FINISHED = 50;

export const isActivePhase = (p: JobPhase): boolean => p === "starting" || p === "running" || p === "cancelling";
export const isFinishedPhase = (p: JobPhase): boolean => p === "done" || p === "error" || p === "cancelled";
const isPending = (j: QueueJob) => j.phase === "waiting" || isActivePhase(j.phase);

/** The active job (at most one). */
export const activeJob = (q: QueueState): QueueJob | null => q.jobs.find((j) => isActivePhase(j.phase)) ?? null;

/** Job to run next: the first pending job, only when no job is active. */
export const nextJob = (q: QueueState): QueueJob | null => (activeJob(q) ? null : (q.jobs.find((j) => j.phase === "waiting") ?? null));

/** Pending or running job for file `pdf`. */
export const pendingFor = (q: QueueState, pdf: string): QueueJob | null => q.jobs.find((j) => j.pdf === pdf && isPending(j)) ?? null;

/** Job of `pdf` that "Dựng lại" can merge into, because it will apply the edits made so far: a rebuild that has not started (a running one
 * read the edits when it started) or a normal translation (edits are locked while it runs); not an append job. */
export const pendingNonAppendFor = (q: QueueState, pdf: string): QueueJob | null =>
  q.jobs.find((j) => j.pdf === pdf && (j.phase === "waiting" ? j.kind !== "append" : j.kind === "translate" && isActivePhase(j.phase))) ??
  null;

/** Pending or running job of `pdf` with its own page range (append, or a normal translation carrying `pages`). */
export const pendingPagesFor = (q: QueueState, pdf: string): QueueJob[] =>
  q.jobs.filter((j) => j.pdf === pdf && isPending(j) && j.pages !== null);

/** Two append requests can share one run unless both translate already translated pages again, in different modes: the pages of a plain
 * append are all untranslated, so the mode of the other request does not touch them. */
const sameRetranslate = (a: RetranslateMode | null | undefined, b: RetranslateMode | null | undefined): boolean => !a || !b || a === b;

/** Pending append job of `pdf` (not running yet: more pages can still be merged into it); with `retranslate`, only one whose mode fits. */
export const waitingAppendFor = (q: QueueState, pdf: string, retranslate: RetranslateMode | null = null): QueueJob | null =>
  q.jobs.find(
    (j) => j.pdf === pdf && j.kind === "append" && j.phase === "waiting" && sameRetranslate(j.options.retranslate, retranslate),
  ) ?? null;

/** What will happen to an append request for `pdf`: merged into the pending append job, or queued as a new job. */
export const appendPlan = (q: QueueState, pdf: string, retranslate: RetranslateMode | null = null): "merge" | "queue" =>
  waitingAppendFor(q, pdf, retranslate) ? "merge" : "queue";

export const waitingCount = (q: QueueState): number => q.jobs.filter((j) => j.phase === "waiting").length;

/** Job id of a queue operation. */
export const actionJobId = (a: QueueAction): string => (a.type === "restore" ? a.job.id : a.id);

const newJob = (a: Enqueue, kind: JobKind, pages: string | null = null, numPages: number | null = null): QueueJob => ({
  id: a.id,
  pdf: a.pdf,
  outDir: a.outDir,
  kind,
  pages,
  numPages,
  options: a.options,
  ...(a.earlierModels?.length ? { earlierModels: a.earlierModels } : {}),
  estimate: a.estimate ?? null,
  phase: "waiting",
  stage: null,
  percent: 0,
  message: "",
  startedAt: null,
  stageStartedAt: {},
  costUsd: 0,
  stderr: [],
  outcome: null,
  result: null,
  error: null,
});

const add = (x: number | null, y: number | null): number | null => (x === null || y === null ? null : x + y);

/** Estimate of two append jobs merged into one (two disjoint page sets); null when either is missing. */
export function mergeEstimates(a: Estimate | null, b: Estimate | null): Estimate | null {
  if (!a || !b) return null;
  const steps =
    a.steps && b.steps
      ? (Object.fromEntries(
          Object.keys(a.steps).map((k) => [k, add(a.steps![k as EstimateStep], b.steps![k as EstimateStep])]),
        ) as Estimate["steps"])
      : null;
  return {
    pages: a.pages + b.pages,
    chars: a.chars + b.chars,
    usd: add(a.usd, b.usd),
    seconds: a.seconds + b.seconds,
    steps,
    rough: a.rough || b.rough,
    imagePages: a.imagePages + b.imagePages,
    runs: Math.max(a.runs, b.runs),
  };
}

/** Money spent after an event: never decreases; the core reports null when there was a call with an unknown price. */
function costAfter(prev: number | null, reported: number | null | undefined): number | null {
  if (reported === null) return null;
  if (typeof reported !== "number" || !Number.isFinite(reported)) return prev;
  return Math.max(prev ?? 0, reported);
}

function update(q: QueueState, id: string, fn: (j: QueueJob) => QueueJob | null): QueueState {
  const i = q.jobs.findIndex((j) => j.id === id);
  if (i < 0) return q;
  const next = fn(q.jobs[i]);
  if (next === q.jobs[i]) return q;
  const jobs = [...q.jobs];
  if (next) jobs[i] = next;
  else jobs.splice(i, 1);
  return { jobs };
}

/** Drop the oldest finished jobs when there are more than `MAX_FINISHED`. */
function trimFinished(jobs: QueueJob[]): QueueJob[] {
  let extra = jobs.filter((j) => isFinishedPhase(j.phase)).length - MAX_FINISHED;
  if (extra <= 0) return jobs;
  return jobs.filter((j) => !(isFinishedPhase(j.phase) && extra-- > 0));
}

/** Final result of the job once the process has exited. */
function finish(j: QueueJob, code: number | null, cancelled: boolean): QueueJob {
  const tail = j.stderr.slice(-TAIL_LINES);
  const base = { ...j, stderr: tail };
  if (j.outcome?.kind === "done" && code === 0) return { ...base, phase: "done", percent: 100, result: j.outcome.result };
  if (cancelled) return { ...base, phase: "cancelled" };
  if (j.outcome?.kind === "error")
    return { ...base, phase: "error", error: { message: j.outcome.message, logPath: j.outcome.logPath, tail, code: j.outcome.code } };
  const how = code === null ? "bị tín hiệu hệ thống dừng" : `mã ${code}`;
  return { ...base, phase: "error", error: { message: `Lõi dịch đã thoát bất ngờ (${how}).`, logPath: null, tail } };
}

/** Time spent downloading so far, kept apart from the time of the steps: `since` is when the current download started. */
function downloadTime(j: QueueJob, stage: Stage, now: number): Pick<QueueJob, "download"> {
  const { ms, since } = j.download ?? { ms: 0, since: null };
  if (stage === "prepare") return { download: { ms, since: since ?? now } };
  return since === null ? { download: j.download } : { download: { ms: ms + Math.max(0, now - since), since: null } };
}

function applyEvent(j: QueueJob, e: TranslateEvent, now: number): QueueJob {
  switch (e.type) {
    case "stage":
      return {
        ...j,
        ...downloadTime(j, e.stage, now),
        stage: e.stage,
        percent: 0,
        message: e.message,
        stageStartedAt: j.stageStartedAt[e.stage] === undefined ? { ...j.stageStartedAt, [e.stage]: now } : j.stageStartedAt,
        costUsd: costAfter(j.costUsd, e.cost_usd),
      };
    case "progress":
      return {
        ...j,
        ...downloadTime(j, e.stage, now),
        stage: e.stage,
        percent: e.percent,
        message: e.message || j.message,
        stageStartedAt: j.stageStartedAt[e.stage] === undefined ? { ...j.stageStartedAt, [e.stage]: now } : j.stageStartedAt,
        costUsd: costAfter(j.costUsd, e.cost_usd),
      };
    case "done":
      return {
        ...j,
        outcome: { kind: "done", result: e.result },
        costUsd: typeof e.result.cost_usd === "number" ? e.result.cost_usd : null,
      };
    case "error":
      return e.cancelled ? j : { ...j, outcome: { kind: "error", message: e.message, logPath: e.log_path, code: e.code ?? null } };
    default:
      return j;
  }
}

export function queueReducer(q: QueueState, a: QueueAction): QueueState {
  switch (a.type) {
    case "add": {
      if (q.jobs.some((j) => j.id === a.id) || pendingFor(q, a.pdf)) return q;
      // the old finished translation of the same file is replaced by the new one
      return { jobs: trimFinished([...q.jobs.filter((j) => j.pdf !== a.pdf), newJob(a, "translate", a.pages ?? null)]) };
    }
    case "rebuild": {
      // merge into an existing normal translation or rebuild; an append job cannot be merged into (it does not rebuild old pages)
      if (q.jobs.some((j) => j.id === a.id) || pendingNonAppendFor(q, a.pdf)) return q;
      const jobs = q.jobs.filter((j) => j.pdf !== a.pdf || isPending(j));
      let at = jobs.findIndex((j) => j.phase === "waiting" && j.kind !== "rebuild");
      if (at < 0) at = jobs.length;
      const lastAppend = jobs.reduce((k, j, i) => (j.pdf === a.pdf && j.kind === "append" && isPending(j) ? i : k), -1);
      jobs.splice(Math.max(at, lastAppend + 1), 0, newJob(a, "rebuild"));
      return { jobs: trimFinished(jobs) };
    }
    case "append": {
      if (q.jobs.some((j) => j.id === a.id)) return q;
      const waiting = waitingAppendFor(q, a.pdf, a.options.retranslate ?? null);
      if (waiting) {
        const total = Math.max(a.numPages, waiting.numPages ?? 0);
        const merged = toSpec(union(parseSpec(waiting.pages, total), parseSpec(a.pages, total)), total) ?? `1-${total}`;
        const retranslate = waiting.options.retranslate ?? a.options.retranslate ?? null;
        return update(q, waiting.id, (j) => ({
          ...j,
          pages: merged,
          numPages: total,
          options: { ...j.options, retranslate },
          estimate: mergeEstimates(j.estimate, a.estimate ?? null),
        }));
      }
      const jobs = q.jobs.filter((j) => j.pdf !== a.pdf || isPending(j));
      return { jobs: trimFinished([...jobs, newJob(a, "append", a.pages, a.numPages)]) };
    }
    case "restore": {
      const job = a.job;
      // the pending job is removed (the document has no other pending or running job: the user may have just requeued it), or an error or stopped card is removed
      if (q.jobs.some((j) => j.id === job.id)) return q;
      if (job.phase === "waiting" ? pendingFor(q, job.pdf) : !(job.phase === "error" || job.phase === "cancelled")) return q;
      const jobs = [...q.jobs];
      jobs.splice(Math.min(Math.max(a.index, 0), jobs.length), 0, job);
      return { jobs };
    }
    case "retry": {
      const j = a.job;
      if (!isFinishedPhase(j.phase) || j.phase === "done") return q;
      const other = a.model && a.model !== j.options.model ? a.model : null;
      const earlier = j.earlierModels ?? [];
      const again: Enqueue = {
        id: a.id,
        pdf: j.pdf,
        outDir: j.outDir,
        options: { ...j.options, ignoreCache: false, ...(other ? { model: other } : {}) },
        earlierModels: other && j.options.model ? [...earlier.filter((m) => m !== j.options.model), j.options.model] : earlier,
        // the price was the other model's
        estimate: other && j.estimate ? { ...j.estimate, usd: null } : j.estimate,
      };
      if (j.kind === "translate") return queueReducer(q, { type: "add", ...again, pages: j.pages });
      if (j.kind === "rebuild") return queueReducer(q, { type: "rebuild", ...again });
      if (j.pages === null || j.numPages === null) return q;
      return queueReducer(q, { type: "append", ...again, pages: j.pages, numPages: j.numPages });
    }
    case "remove":
      return update(q, a.id, (j) => (isActivePhase(j.phase) ? j : null));
    case "cancel":
      return update(q, a.id, (j) =>
        j.phase === "waiting" ? null : j.phase === "starting" || j.phase === "running" ? { ...j, phase: "cancelling" } : j,
      );
    case "starting": {
      if (activeJob(q)) return q;
      return update(q, a.id, (j) => (j.phase === "waiting" ? { ...j, phase: "starting", startedAt: a.now ?? Date.now() } : j));
    }
    case "started":
      return update(q, a.id, (j) => (j.phase === "starting" ? { ...j, phase: "running" } : j));
    case "start_failed":
      return update(q, a.id, (j) => {
        if (!isActivePhase(j.phase)) return j;
        // Stopped before the core got to run: Rust returns "Đã hủy" (cancelled); that is the user's intent, not an error.
        if (j.phase === "cancelling" || a.message.includes("Đã hủy")) return { ...j, phase: "cancelled" };
        return { ...j, phase: "error", error: { message: a.message, logPath: null, tail: [] } };
      });
    case "event":
      return update(q, a.id, (j) => (isActivePhase(j.phase) ? applyEvent(j, a.event, a.now ?? Date.now()) : j));
    case "stderr":
      return update(q, a.id, (j) => (isActivePhase(j.phase) ? { ...j, stderr: [...j.stderr, a.line].slice(-STDERR_KEPT) } : j));
    case "exit":
      return update(q, a.id, (j) => (isActivePhase(j.phase) ? finish(j, a.code, a.cancelled) : j));
  }
}

let seq = 0;
/** Job id sent to Rust: letters, digits and `-` (Rust checks again). */
export const newJobId = (): string => `j${Date.now().toString(36)}-${(seq++).toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
