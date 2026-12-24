import { describe, expect, it } from "vitest";
import { emptyQueue, type QueueJob, type QueueState, queueReducer } from "../state/queue";
import type { TranslateEvent } from "../translate/client";
import type { Estimate } from "../translate/estimate";
import fresh from "./fixtures/progress-fresh.jsonl?raw";
import reused from "./fixtures/progress-glossary-reused.jsonl?raw";
import { explainError, formatDuration, isFinishing, overallPercent, pagesDone, remainingSeconds, stepViews } from "./job-view";
import { last } from "./test-utils";

// Two event streams recorded for real from `twinlex translate --progress-json` (BERT pages 1-2, model stubbed via
// packages/core/tests/support/stub_llm.py): the first run (the PDF has a text layer, so no OCR) and a rerun in the same directory (the
// glossary is reused, so no term extraction). `t` is seconds since the process started.
type Line = { t: number; event: TranslateEvent };
const parse = (raw: string): Line[] =>
  raw
    .trim()
    .split("\n")
    .map((l) => JSON.parse(l) as Line);

const estimate: Estimate = {
  pages: 2,
  chars: 8000,
  usd: 0.002,
  seconds: 21,
  steps: { ocr: null, glossary: 2, translate: 10, map: 9 },
  rough: false,
  imagePages: 0,
  runs: 3,
};
const options = { model: "openai/stub", noReview: false, ignoreCache: false };

/** Replays the event stream up to (and including) the first line matching `until`; returns the job at that point. */
function replay(lines: Line[], until: (l: Line) => boolean = () => false, est: Estimate | null = estimate): QueueJob {
  let q: QueueState = queueReducer(emptyQueue, {
    type: "add",
    id: "j",
    pdf: "/fixture/bert.pdf",
    outDir: "/fixture/bert-vi",
    options,
    estimate: est,
  });
  q = queueReducer(q, { type: "starting", id: "j", now: 0 });
  q = queueReducer(q, { type: "started", id: "j" });
  for (const line of lines) {
    q = queueReducer(q, { type: "event", id: "j", event: line.event, now: line.t * 1000 });
    if (until(line)) break;
  }
  return q.jobs[0];
}

const states = (job: QueueJob) => stepViews(job).map((s) => s.state);

describe("hàng đợi với chuỗi sự kiện thật của lõi", () => {
  const run = parse(fresh);
  const again = parse(reused);

  it("ba bước: OCR bỏ qua khi PDF có lớp chữ; rút thuật ngữ rồi dịch", () => {
    const start = replay(run, (l) => l.event.type === "stage");
    expect(states(start)).toEqual(["skip", "active", "todo"]);
    const translating = replay(run, (l) => l.event.type === "stage" && l.event.stage === "translate");
    expect(states(translating)).toEqual(["skip", "done", "active"]);
    expect(stepViews(translating)[1].percent).toBe(100);
  });

  it("chạy lại cùng thư mục: lõi dùng lại bảng thuật ngữ, bước đó ghi bỏ qua", () => {
    const job = replay(again, (l) => l.event.type === "progress");
    expect(states(job)).toEqual(["skip", "skip", "active"]);
    expect(stepViews(job).map((s) => s.label)).toEqual(["Đọc chữ (OCR)", "Rút thuật ngữ", "Dịch và dựng PDF"]);
  });

  it("thời gian còn lại tính theo từng bước, trừ phần đã chạy của bước hiện tại theo phần trăm", () => {
    const glossaryHalf = replay(run, (l) => l.event.type === "progress" && l.event.percent === 50);
    expect(remainingSeconds(glossaryHalf)).toBeCloseTo(2 * 0.5 + 10 + 9);
    const paragraphs = replay(run, (l) => l.event.type === "progress" && l.event.message === "Translate Paragraphs");
    expect(paragraphs.percent).toBe(40.5);
    expect(remainingSeconds(paragraphs)).toBeCloseTo(10 * (1 - 0.405) + 9);
    // the translate step has run, so OCR and term extraction no longer count, even though the estimate has numbers for them
    const reusedHalf = replay(again, (l) => l.event.type === "progress" && l.event.percent >= 50, {
      ...estimate,
      steps: { ...estimate.steps!, ocr: 30 },
      imagePages: 1,
    });
    expect(remainingSeconds(reusedHalf)).toBeCloseTo(10 * (1 - reusedHalf.percent / 100) + 9);
    expect(overallPercent(paragraphs, 10_100)).toBeGreaterThan(0);
  });

  it("dựng bản đồ đoạn (phần trăm đứng ở 100) là Đang hoàn tất, không đoán thời gian", () => {
    const job = replay(run, (l) => l.event.type === "progress" && l.event.message === "Dựng bản đồ đoạn");
    expect(isFinishing(job)).toBe(true);
    expect(remainingSeconds(job)).toBeNull();
    expect(overallPercent(job, 12_000)).toBe(100);
  });

  it("thiếu số liệu thì không có thời gian còn lại", () => {
    expect(remainingSeconds(replay(run, (l) => l.event.type === "progress", null))).toBeNull();
    expect(remainingSeconds(replay(run, (l) => l.event.type === "progress", { ...estimate, steps: null, rough: true }))).toBeNull();
    expect(
      remainingSeconds(replay(run, (l) => l.event.type === "progress", { ...estimate, steps: { ...estimate.steps!, map: null } })),
    ).toBeNull();
  });

  it("tiền đã tốn theo cost_usd của sự kiện, không giảm, cuối cùng bằng result.cost_usd", () => {
    const seen: number[] = [];
    run.forEach((_, i) => seen.push(replay(run.slice(0, i + 1)).costUsd ?? NaN));
    expect(seen).toEqual([...seen].sort((a, b) => a - b));
    const done = last(run).event;
    expect(done.type).toBe("done");
    expect(last(seen)).toBe(done.type === "done" ? done.result.cost_usd : NaN);
    expect(replay(run, (l) => l.event.type === "stage").costUsd).toBe(0);
  });

  it("job dừng giữa bước dịch: số trang đã dịch suy từ phần trăm", () => {
    const job = replay(run, (l) => l.event.type === "progress" && l.event.message === "Translate Paragraphs");
    expect(pagesDone(job)).toEqual({ done: 0, total: 2 });
    const later = replay(run, (l) => l.event.type === "progress" && l.event.stage === "translate" && l.event.percent >= 90);
    expect(pagesDone(later)).toEqual({ done: 1, total: 2 });
  });
});

describe("lời giải thích lỗi", () => {
  const err = (message: string) => explainError({ phase: "error", error: { message, logPath: null, tail: [] } });
  it("theo bảng chuyển thông báo của lõi", () => {
    expect(err("thiếu key cho model openai/gpt: đặt OPENAI_API_KEY trong .env").title).toBe("Thiếu key của nhà cung cấp");
    expect(err("litellm.AuthenticationError: Incorrect API key (401)").title).toBe("Key bị từ chối");
    expect(err("OpenrouterException - 402 Payment Required").title).toBe("Tài khoản hết hạn mức");
    expect(err("litellm.RateLimitError: 429 Too Many Requests").fix).toBe("retry");
    expect(err("litellm.APIConnectionError: Connection refused").title).toBe("Mất kết nối tới nhà cung cấp");
    expect(err("Lõi dịch đã thoát bất ngờ (mã 1).").fix).toBe("core");
    expect(err("điều gì đó lạ").title).toBe("Lỗi khi dịch");
    expect(explainError({ phase: "cancelled", error: null }).title).toBe("Đã dừng");
    expect(err("thiếu key cho model x").fix).toBe("settings");
  });

  it("thời lượng gọn", () => {
    expect(formatDuration(45)).toBe("45 giây");
    expect(formatDuration(600)).toBe("10 phút");
    expect(formatDuration(3900)).toBe("1 giờ 05 phút");
  });
});
