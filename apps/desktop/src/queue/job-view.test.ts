import { describe, expect, it } from "vitest";
import { last } from "../library/test-utils";
import { emptyQueue, type QueueJob, type QueueState, queueReducer } from "../state/queue";
import type { TranslateEvent } from "../translate/client";
import type { Estimate } from "../translate/estimate";
import fresh from "./fixtures/progress-fresh.jsonl?raw";
import reused from "./fixtures/progress-glossary-reused.jsonl?raw";
import {
  explainError,
  formatDuration,
  isFinishing,
  overallPercent,
  pagesDone,
  preparingLine,
  remainingSeconds,
  runningLine,
  stepViews,
} from "./job-view";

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
    expect(remainingSeconds(paragraphs)).toBeCloseTo(10 * (1 - 0.405 / 0.95) + 9);
    // the translate step has run, so OCR and term extraction no longer count, even though the estimate has numbers for them
    const reusedHalf = replay(again, (l) => l.event.type === "progress" && l.event.percent >= 50, {
      ...estimate,
      steps: { ...estimate.steps!, ocr: 30 },
      imagePages: 1,
    });
    expect(remainingSeconds(reusedHalf)).toBeCloseTo(10 * (1 - reusedHalf.percent / 95) + 9);
    expect(overallPercent(paragraphs, 10_100)).toBeGreaterThan(0);
  });

  it("dịch xong chữ (từ 95%) là Đang hoàn tất, không đoán thời gian; job còn chạy thì thanh không đầy 100%", () => {
    const job = replay(run, (l) => l.event.type === "progress" && l.event.message === "Dựng bản đồ đoạn");
    expect(isFinishing(job)).toBe(true);
    expect(remainingSeconds(job)).toBeNull();
    expect(overallPercent(job, 12_000)).toBe(99);
    expect(isFinishing({ ...job, percent: 95 })).toBe(true);
    expect(isFinishing({ ...job, percent: 94 })).toBe(false);
    expect(overallPercent({ ...job, percent: 94.9 }, 9_000_000)).toBeLessThanOrEqual(95);
    expect(overallPercent({ ...job, percent: 97 }, 12_000)).toBe(97);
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

describe("tải phần cần cho lần dịch đầu", () => {
  const message = "Đang tải phần nhận diện bố cục (75 MB, chỉ một lần)";
  const download = (from: number, to: number): Line[] => [
    { t: from, event: { type: "stage", stage: "prepare", message, cost_usd: 0 } },
    ...[0, 42, 100].map(
      (percent, i): Line => ({
        t: from + ((to - from) * i) / 2,
        event: { type: "progress", stage: "prepare", percent, current: null, total: null, message, cost_usd: 0 },
      }),
    ),
  ];
  const DOWNLOAD_S = 60;
  const afterDownload = parse(fresh).map((l) => ({ ...l, t: l.t + DOWNLOAD_S }));
  const run = [...download(1, 1 + DOWNLOAD_S), ...afterDownload];

  it("có lời riêng kèm phần trăm, không thuộc ba bước, không có thanh đầy rồi về 0", () => {
    const job = replay(run, (l) => l.event.type === "progress" && l.event.percent === 42);
    expect(preparingLine(job)).toBe(`${message} · 42%`);
    expect(runningLine(job)).toEqual({ text: `${message} · 42%`, left: null });
    expect(states(job)).toEqual(["todo", "todo", "todo"]);
    expect(overallPercent(job, 30_000)).toBeNull();
    expect(remainingSeconds(job)).toBeNull();
    expect(pagesDone(job)).toEqual({ done: 0, total: 2 });
  });

  it("tải sau bước OCR: bước OCR vẫn là đã xong", () => {
    const ocr: Line = { t: 0.5, event: { type: "stage", stage: "ocr", message: "", cost_usd: 0 } };
    expect(states(replay([ocr, ...download(1, 2)]))).toEqual(["done", "todo", "todo"]);
  });

  it("thời gian tải không tính vào phần đã làm: thanh giống hệt lần chạy không phải tải, và không chạy lùi", () => {
    const plain = parse(fresh);
    const bar = (lines: Line[], n: number) => overallPercent(replay(lines.slice(0, n)), lines[n - 1].t * 1000);
    const without = plain.map((_, i) => bar(plain, i + 1)).slice(0, -1);
    const withDownload = afterDownload.map((_, i) => bar(run, run.length - afterDownload.length + i + 1)).slice(0, -1);
    withDownload.forEach((value, i) => {
      // the download starts at 1 s and the first step 1 s after its end: at most that much is counted differently
      expect(Math.abs((value ?? 0) - (without[i] ?? 0))).toBeLessThan(6);
    });
    const numbers = withDownload.filter((v) => v !== null);
    expect(numbers).toEqual([...numbers].sort((a, b) => a - b));
  });
});

describe("lời giải thích lỗi", () => {
  const err = (message: string) => explainError({ phase: "error", error: { message, logPath: null, tail: [] } });
  it("theo bảng chuyển thông báo của lõi", () => {
    expect(err("thiếu key cho model openai/gpt: đặt OPENAI_API_KEY trong .env").title).toBe("Thiếu key của nhà cung cấp");
    expect(err("Incorrect API key (401)").title).toBe("Key bị từ chối");
    expect(err("OpenrouterException - 402 Payment Required").title).toBe("Tài khoản hết hạn mức");
    expect(err("429 Too Many Requests").fix).toBe("retry");
    expect(err("Connection refused").title).toBe("Mất kết nối tới nhà cung cấp");
    expect(err("chưa đăng nhập Claude (model claude/x)")).toMatchObject({ title: "Chưa đăng nhập tài khoản", fix: "settings" });
    expect(err("Phiên đăng nhập Claude đã hết hạn, hãy đăng nhập lại.").title).toBe("Chưa đăng nhập tài khoản");
    expect(err("Chưa nhập API key cho OpenAI.").title).toBe("Thiếu key của nhà cung cấp");
    expect(err("Chưa lưu key OPENAI_API_KEY cho OpenAI.").title).toBe("Thiếu key của nhà cung cấp");
    expect(err("Lõi dịch đã thoát bất ngờ (mã 1).").fix).toBe("core");
    expect(err("điều gì đó lạ").title).toBe("Lỗi khi dịch");
    expect(explainError({ phase: "cancelled", error: null }).title).toBe("Đã dừng");
    expect(err("thiếu key cho model x").fix).toBe("settings");
  });

  it("theo mã lỗi trước, không đọc câu chữ; lời khác nhau cho tài khoản, gói và key", () => {
    const by = (code: string, model: string | null) =>
      explainError({ phase: "error", error: { message: "429 lạ", logPath: null, tail: [], code }, options: { ...options, model } });
    expect(by("auth", "claude/x")).toMatchObject({ title: "Đã mất đăng nhập Claude", fix: "settings", resume: true });
    expect(by("auth", "openrouter-account/a/b").title).toBe("Đã mất đăng nhập OpenRouter");
    expect(by("auth", "anthropic/x")).toMatchObject({ title: "Key bị từ chối", fix: "settings" });
    expect(by("auth", "zai/x").title).toBe("Key bị từ chối");
    expect(by("plan_limit", "claude/x")).toMatchObject({ title: "Gói Claude đã hết lượt", fix: "limit", resume: true });
    expect(by("billing", "claude/x").title).toBe("Gói Claude đòi trả thêm tiền");
    expect(by("billing", "openrouter/x")).toMatchObject({ title: "Tài khoản hết tiền", fix: "limit" });
    expect(by("gateway", null)).toMatchObject({ title: "Cổng model không chạy được", fix: "core" });
    // requests that kept failing left paragraphs untranslated
    expect(by("network", null)).toMatchObject({ title: "Không gọi được nhà cung cấp", fix: "retry", resume: true });
    expect(by("rate_limit", null)).toMatchObject({ title: "Nhà cung cấp đang giới hạn số lần gọi", fix: "retry", resume: true });
    expect(by("internal", null)).toMatchObject({ title: "Lượt gọi model bị lỗi", resume: true });
    for (const code of ["network", "rate_limit", "internal"]) expect(by(code, null).hint).toMatch(/Phần đã dịch được giữ lại.*Dịch tiếp/);
    expect(by("bad_request", "openai/x").fix).toBe("settings");
    // no advice to fall back to a paid key
    for (const code of ["auth", "plan_limit", "billing"]) expect(by(code, "claude/x").hint).not.toMatch(/key/i);
    // a code this app does not know yet falls back to the message
    expect(by("ma_moi", null).title).toBe("Nhà cung cấp đang giới hạn số lần gọi");
  });

  it("thời lượng gọn", () => {
    expect(formatDuration(45)).toBe("45 giây");
    expect(formatDuration(600)).toBe("10 phút");
    expect(formatDuration(3900)).toBe("1 giờ 05 phút");
  });
});

describe("lỗi về file và câu bị cắt", () => {
  it.each([
    ["pdf_password", /mật khẩu/],
    ["pdf_broken", /hỏng/],
    ["pdf_translated", /đã là bản dịch/],
    ["disk_full", /đầy/],
    ["asset_download", /Chưa tải được phần cần cho lần dịch đầu/],
    ["file_access", /ghi được file/],
    ["truncated", /cắt ngang/],
  ])("mã %s có câu giải thích riêng", (code, title) => {
    expect(explainError({ phase: "error", error: { code, message: "lỗi", logPath: null, tail: [] } }).title).toMatch(title);
  });
});
