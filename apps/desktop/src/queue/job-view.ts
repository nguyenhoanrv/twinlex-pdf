// Pure part of a queue job: three steps derived from the core's real `stage` event stream, remaining time per step (the per-step time
// estimate from `estimate.ts` captured at enqueue time), the number of translated pages, and error explanations in plain language.
import { count, parseSpec } from "../pdf/page-set";
import type { QueueJob } from "../state/queue";
import type { Stage } from "../translate/client";
import { accountNameOf, planOf } from "../translate/plans";

/** The steps of a translation. `prepare` is not one: it only occurs the first time, and is shown by its own message (`preparingLine`). */
export type StepStage = Exclude<Stage, "prepare">;

export const STEPS: readonly { stage: StepStage; label: string }[] = [
  { stage: "ocr", label: "Đọc chữ (OCR)" },
  { stage: "glossary", label: "Rút thuật ngữ" },
  { stage: "translate", label: "Dịch và dựng PDF" },
];

/** done: passed; active: running; skip: a later step ran but this one did not (PDF has text layer, glossary reused); todo: not reached. */
export type StepState = "done" | "active" | "skip" | "todo";

export interface StepView {
  stage: StepStage;
  label: string;
  state: StepState;
  /** Step percentage (0–100). */
  percent: number;
}

/** What is being downloaded and how far it is ("Đang tải … · 42%"), or null when nothing is. The percentage stays in the text: a bar would
 * fill up and start again from zero when the first step begins. */
export const preparingLine = (job: Pick<QueueJob, "stage" | "message" | "percent">): string | null =>
  job.stage === "prepare" ? `${job.message} · ${Math.round(job.percent)}%` : null;

const order = (s: Stage) => STEPS.findIndex((x) => x.stage === s);

export function stepViews(job: Pick<QueueJob, "stage" | "percent" | "stageStartedAt" | "phase">): StepView[] {
  const current = job.stage ? order(job.stage) : -1;
  const finished = job.phase === "done";
  return STEPS.map(({ stage, label }, i) => {
    const seen = job.stageStartedAt[stage] !== undefined;
    let state: StepState;
    if (job.stage === "prepare")
      state = seen ? "done" : "todo"; // a download can come after the OCR step
    else if (i === current && !finished) state = "active";
    else if (seen && (i < current || finished)) state = "done";
    else if (!seen && (i < current || finished)) state = "skip";
    else state = "todo";
    const percent = state === "done" ? 100 : state === "active" ? job.percent : 0;
    return { stage, label, state, percent };
  });
}

/** Percentage of the translate step at which the text is translated and the core goes on to finish the PDF (`TRANSLATED` in
 * packages/core/src/twinlex/pipeline/context.py). */
export const FINISHING_FROM = 95;

/** The text is translated: the core is finishing the PDF (contents page, figures, headings), building the segment map and writing results. */
export const isFinishing = (job: Pick<QueueJob, "phase" | "stage" | "percent">): boolean =>
  job.phase === "running" && job.stage === "translate" && job.percent >= FINISHING_FROM;

/** Share of the text translated in the translate step (0–1). */
const translatedShare = (percent: number): number => Math.min(Math.max(percent, 0) / FINISHING_FROM, 1);

/** Seconds left for the running job; null when data is missing (no per-step estimate, or a step still ahead was never measured). */
export function remainingSeconds(job: Pick<QueueJob, "stage" | "percent" | "stageStartedAt" | "phase" | "estimate">): number | null {
  const steps = job.estimate?.steps;
  if (!steps || isFinishing(job) || job.stage === "prepare") return null;
  let left = 0;
  for (const step of stepViews(job)) {
    if (step.state === "done" || step.state === "skip") continue;
    const seconds = steps[step.stage];
    // OCR only runs when there are image pages: if the estimate has no image pages, this step does not count
    if (step.stage === "ocr" && step.state === "todo" && !job.estimate!.imagePages) continue;
    if (seconds === null) return null;
    const share = step.stage === "translate" ? translatedShare(step.percent) : Math.min(Math.max(step.percent, 0), 100) / 100;
    left += step.state === "active" ? seconds * (1 - share) : seconds;
  }
  if (steps.map === null) return null;
  return left + steps.map;
}

/** A running job never shows 100%: the bar would stand full while there is still work. */
const RUNNING_MAX = 99;

/** Completed share of the whole job by estimated time; without data, the percentage of the running step. */
export function overallPercent(job: QueueJob, now: number): number | null {
  if (job.phase === "waiting" || job.phase === "starting" || !job.stage || job.stage === "prepare") return null;
  if (isFinishing(job)) return Math.min(RUNNING_MAX, job.percent);
  const left = remainingSeconds(job);
  const elapsed = elapsedSeconds(job, now);
  const ran = elapsed === null ? null : elapsed - (job.download?.ms ?? 0) / 1000; // the estimate knows nothing of downloads
  if (left === null || ran === null || ran + left <= 0) return Math.min(RUNNING_MAX, job.percent);
  // the finishing part starts at FINISHING_FROM: staying below it keeps the bar from going back
  return Math.min(FINISHING_FROM, (100 * ran) / (ran + left));
}

/** Seconds elapsed since the core started. */
export const elapsedSeconds = (job: Pick<QueueJob, "startedAt">, now: number): number | null =>
  job.startedAt === null ? null : Math.max(0, (now - job.startedAt) / 1000);

/** Formats as "1 giờ 05 phút", "12 phút", "45 giây". */
export function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s} giây`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} phút`;
  return `${Math.floor(m / 60)} giờ ${String(m % 60).padStart(2, "0")} phút`;
}

/** Page count of the job: from the estimate at enqueue time, or the page range captured at enqueue time; null when unknown. */
export function jobPages(job: Pick<QueueJob, "estimate" | "pages" | "numPages">): number | null {
  if (job.estimate) return job.estimate.pages;
  if (job.pages && job.numPages) {
    try {
      return count(parseSpec(job.pages, job.numPages));
    } catch {
      return null;
    }
  }
  return null;
}

/**
 * Pages translated when the job stopped, derived from the percentage of the last `progress` event of the translate step (BabelDOC
 * reports progress across all pages); null when the page count is unknown.
 */
export function pagesDone(job: QueueJob): { done: number; total: number } | null {
  const total = jobPages(job);
  if (total === null) return null;
  const done = job.stage === "translate" ? Math.floor(translatedShare(job.percent) * total) : 0;
  return { done, total };
}

/** `limit`: the quota or the money is used up; waiting, paying or another model helps. */
export type ErrorFix = "settings" | "retry" | "core" | "limit";

export interface ErrorExplanation {
  /** Cause in plain language. */
  title: string;
  /** How to fix it. */
  hint: string;
  fix: ErrorFix;
  /** Failed model calls ended the run and the core kept what it had translated: the button says "Dịch tiếp" instead of "Thử lại". */
  resume?: boolean;
}

const RATE_LIMIT: ErrorExplanation = {
  title: "Nhà cung cấp đang giới hạn số lần gọi",
  hint: "Đợi vài phút rồi bấm Thử lại. Phần đã dịch được giữ lại.",
  fix: "retry",
};
const NETWORK: ErrorExplanation = {
  title: "Mất kết nối tới nhà cung cấp",
  hint: "Kiểm tra mạng rồi bấm Thử lại. Phần đã dịch được giữ lại.",
  fix: "retry",
};

/** Explanation of an error code of the core (packages/gateway/README.md plus `gateway` and `truncated` for model calls, and the file
 * codes of packages/core/src/twinlex/file_errors.py); null for a code without its own wording. */
function explainCode(code: string, model: string | null): ErrorExplanation | null {
  const plan = planOf(model);
  const account = accountNameOf(model);
  switch (code) {
    case "auth":
      return {
        ...(account
          ? { title: `Đã mất đăng nhập ${account}`, hint: "Đăng nhập lại trong Cài đặt rồi bấm Dịch tiếp. Phần đã dịch được giữ lại." }
          : { title: "Key bị từ chối", hint: "Key sai hoặc đã bị thu hồi. Sửa key trong Cài đặt rồi bấm Dịch tiếp." }),
        fix: "settings",
        resume: true,
      };
    case "plan_limit":
      return {
        title: plan ? `Gói ${plan.name} đã hết lượt` : "Gói đang dùng đã hết lượt",
        hint: "Phần đã dịch được giữ lại. Đợi gói có lượt mới rồi bấm Dịch tiếp, hoặc đổi model để dịch phần còn lại.",
        fix: "limit",
        resume: true,
      };
    case "billing":
      return {
        ...(plan
          ? {
              title: `Gói ${plan.name} đòi trả thêm tiền`,
              hint: "Phần đã dịch được giữ lại. Xem lại mức dùng của gói rồi bấm Dịch tiếp, hoặc đổi model để dịch phần còn lại.",
            }
          : {
              title: "Tài khoản hết tiền",
              hint: "Phần đã dịch được giữ lại. Nạp thêm tiền ở nhà cung cấp rồi bấm Dịch tiếp, hoặc đổi model để dịch phần còn lại.",
            }),
        fix: "limit",
        resume: true,
      };
    case "gateway":
      return {
        title: "Cổng model không chạy được",
        hint: "Kiểm tra lõi twinlex trong Cài đặt hoặc cài lại ứng dụng, rồi bấm Dịch tiếp.",
        fix: "core",
        resume: true,
      };
    case "rate_limit":
      return {
        title: RATE_LIMIT.title,
        hint: "Còn đoạn chưa dịch được. Phần đã dịch được giữ lại: đợi vài phút rồi bấm Dịch tiếp để dịch phần còn thiếu.",
        fix: "retry",
        resume: true,
      };
    case "network":
      return {
        title: "Không gọi được nhà cung cấp",
        hint: "Mất mạng hoặc nhà cung cấp đang gặp sự cố, nên còn đoạn chưa dịch được. Phần đã dịch được giữ lại: kiểm tra mạng rồi bấm Dịch tiếp để dịch phần còn thiếu.",
        fix: "retry",
        resume: true,
      };
    case "internal":
      return {
        title: "Lượt gọi model bị lỗi",
        hint: "Còn đoạn chưa dịch được. Phần đã dịch được giữ lại: bấm Dịch tiếp để dịch phần còn thiếu, hoặc xem nhật ký để biết chi tiết.",
        fix: "retry",
        resume: true,
      };
    case "truncated":
      return {
        title: "Model trả lời bị cắt ngang",
        hint: "Model không viết hết được câu trả lời trong giới hạn độ dài của nó, nên không đoạn nào dùng được. Đổi model trong Cài đặt rồi dịch lại tài liệu.",
        fix: "settings",
      };
    case "pdf_password":
      return {
        title: "PDF có mật khẩu",
        hint: "Mở file bằng trình đọc PDF, gỡ mật khẩu (lưu bản không khóa), rồi thêm lại bản đó.",
        fix: "retry",
      };
    case "pdf_broken":
      return {
        title: "File PDF bị hỏng",
        hint: "Không đọc được file. Tải lại file, hoặc mở bằng trình đọc PDF rồi lưu thành bản mới và thêm lại.",
        fix: "retry",
      };
    case "pdf_translated":
      return {
        title: "File này đã là bản dịch",
        hint: "Hãy thêm file gốc chưa dịch.",
        fix: "retry",
      };
    case "disk_full":
      return {
        title: "Ổ đĩa đã đầy",
        hint: "Giải phóng thêm dung lượng rồi bấm Thử lại. Phần đã dịch và đã lưu trước đó không phải dịch lại.",
        fix: "retry",
      };
    case "asset_download":
      return {
        title: "Chưa tải được phần cần cho lần dịch đầu",
        hint: "Kiểm tra mạng rồi bấm Thử lại. Lượt này chưa tốn tiền gọi AI.",
        fix: "retry",
      };
    case "file_access":
      return {
        title: "Không đọc hoặc ghi được file",
        hint: "Đóng chương trình đang mở file này hoặc bản dịch của nó, kiểm tra quyền của thư mục, rồi bấm Thử lại.",
        fix: "retry",
      };
    case "bad_request":
      return {
        title: "Model từ chối yêu cầu",
        hint: "Tên model có thể sai, hoặc model không dịch được văn bản. Đổi model trong Cài đặt rồi dịch lại tài liệu.",
        fix: "settings",
      };
    default:
      return null;
  }
}

/**
 * Sentences for errors without a code: a run that could not start (the app's own check, the core's configuration check, no core at all) and
 * messages that quote an HTTP status. The first matching row wins.
 */
const ERROR_TABLE: readonly { test: RegExp; explain: ErrorExplanation }[] = [
  {
    test: /chưa đăng nhập|phiên đăng nhập .*hết hạn/i,
    explain: { title: "Chưa đăng nhập tài khoản", hint: "Đăng nhập trong Cài đặt rồi bấm Thử lại.", fix: "settings" },
  },
  {
    test: /thiếu key|chưa lưu key|chưa nhập (api key|đủ thông tin)|chưa chọn ai để dịch|missing.*api[_ ]?key|api[_ ]?key.*(not set|missing)|chưa chọn file cấu hình/i,
    explain: { title: "Thiếu key của nhà cung cấp", hint: "Nhập key trong Cài đặt rồi bấm Thử lại.", fix: "settings" },
  },
  {
    test: /\b401\b|invalid.*api.?key|unauthori[sz]ed/i,
    explain: { title: "Key bị từ chối", hint: "Key sai hoặc đã bị thu hồi. Sửa key trong Cài đặt rồi bấm Thử lại.", fix: "settings" },
  },
  {
    test: /\b402\b|insufficient.*(credit|quota|fund)|payment required/i,
    explain: {
      title: "Tài khoản hết hạn mức",
      hint: "Nạp thêm tiền hoặc đổi key ở nhà cung cấp rồi bấm Thử lại. Phần đã dịch được giữ lại.",
      fix: "settings",
    },
  },
  { test: /\b429\b|rate.?limit|too many requests/i, explain: RATE_LIMIT },
  {
    test: /connection (refused|reset|error)|timed? ?out|network|getaddrinfo|name resolution|ENOTFOUND|ECONNREFUSED/i,
    explain: NETWORK,
  },
  {
    test: /không tìm thấy lõi|lõi dịch đã thoát bất ngờ|không chạy được lõi|No such file or directory|failed to spawn/i,
    explain: { title: "Lõi dịch không chạy được", hint: "Kiểm tra lõi twinlex trong Cài đặt rồi bấm Thử lại.", fix: "core" },
  },
];

const CANCELLED: ErrorExplanation = {
  title: "Đã dừng",
  hint: "Bấm Thử lại để dịch tiếp; phần đã dịch được giữ lại nên không phải trả tiền lại.",
  fix: "retry",
};
const UNKNOWN: ErrorExplanation = { title: "Lỗi khi dịch", hint: "Xem nhật ký để biết chi tiết, rồi bấm Thử lại.", fix: "retry" };

export function explainError(job: Pick<QueueJob, "phase" | "error"> & Partial<Pick<QueueJob, "options">>): ErrorExplanation {
  if (job.phase === "cancelled") return CANCELLED;
  const known = job.error?.code ? explainCode(job.error.code, job.options?.model ?? null) : null;
  if (known) return known;
  const message = job.error?.message ?? "";
  return ERROR_TABLE.find((row) => row.test.test(message))?.explain ?? UNKNOWN;
}

/** The model chosen in Settings, when a job that failed model calls ended can go on with it: another one than the job's. */
export function nextModel(job: QueueJob, settingsModel: string): string | null {
  const model = settingsModel.trim();
  const why = explainError(job);
  // Without the gateway (`core`) no model can be called
  return job.phase === "error" && why.resume && why.fix !== "core" && model && model !== job.options.model ? model : null;
}

/** Every model that worked on the job, once it has gone on with another one; empty for the usual single model. */
export const modelsUsed = (job: Pick<QueueJob, "earlierModels" | "options">): string[] =>
  job.earlierModels?.length ? [...job.earlierModels, ...(job.options.model ? [job.options.model] : [])] : [];

/** Subline of the running job: current step and remaining time. */
export function runningLine(job: QueueJob): { text: string; left: number | null } {
  if (job.phase === "starting" || !job.stage) return { text: "Đang khởi động lõi dịch…", left: null };
  if (job.phase === "cancelling") return { text: "Đang dừng…", left: null };
  const preparing = preparingLine(job);
  if (preparing) return { text: preparing, left: null };
  if (isFinishing(job)) return { text: `Bước 3/3: Đang hoàn tất${job.message ? ` · ${job.message}` : ""}`, left: null };
  const i = STEPS.findIndex((s) => s.stage === job.stage);
  // the translate step has parts of its own (reading the layout, waiting for the AI, writing the PDF)
  const doing = job.stage === "translate" && job.message ? job.message : STEPS[i].label;
  return { text: `Bước ${i + 1}/3: ${doing}`, left: remainingSeconds(job) };
}
