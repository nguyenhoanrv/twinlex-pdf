import { describe, expect, it } from "vitest";
import type { RunRecord } from "../translate/sidecar";
import { summarizeRuns } from "./run-stats";

const M = "openrouter/deepseek/deepseek-chat";
const pass = (cost_usd: number | null, calls = 10) => ({ prompt_tokens: 1000 * calls, completion_tokens: 300 * calls, calls, cost_usd });
const zero = { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 };

const run = (over: Partial<RunRecord>): RunRecord => ({
  pdf: "/a/bai-bao.pdf",
  out_dir: "/a/bai-bao-vi",
  run_id: "r",
  kind: "translate",
  status: "ok",
  started_at: "2026-10-28T09:15:00+07:00",
  finished_at: "2026-10-28T09:20:00+07:00",
  model: M,
  review_model: M,
  pages: "1-16",
  page_count: 16,
  chars: 62710,
  usage: { glossary: pass(0.04), draft: pass(0.1), review: pass(0.13) },
  cost_usd: 0.27,
  timing: { ocr_s: null, glossary_s: 40, translate_s: 230, map_s: 30 },
  reviewed_items: 300,
  changed_items: 45,
  ...over,
});

describe("summarizeRuns", () => {
  it("tháng có dựng lại không làm mất tiền của tháng trước", () => {
    const s = summarizeRuns([
      run({ run_id: "t" }),
      run({
        run_id: "rb",
        kind: "rebuild",
        started_at: "2026-11-02T14:00:00+07:00",
        pages: "3-5",
        page_count: 3,
        usage: { glossary: zero, draft: pass(0.002, 1), review: zero },
        cost_usd: 0.002,
        reviewed_items: 0,
        changed_items: 0,
      }),
    ]);
    expect(s.months.map((m) => [m.month, m.runs, m.pages])).toEqual([
      ["2026-10", 1, 16],
      ["2026-11", 1, 0],
    ]);
    expect(s.months[0].usd).toBeCloseTo(0.27, 9);
    expect(s.months[1].usd).toBeCloseTo(0.002, 9);
    expect(s.total.usd).toBeCloseTo(0.272, 9);
    expect(s.total.pages).toBe(16);
  });

  it("lần lỗi và lần bị hủy được tính vào tiền đã tiêu nhưng không vào trang đã dịch", () => {
    const s = summarizeRuns([
      run({ pdf: "/a/sach.pdf", started_at: "2026-11-05T08:00:00+07:00", page_count: 22, cost_usd: 0.35 }),
      run({
        pdf: "/a/sach.pdf",
        kind: "append",
        status: "error",
        started_at: "2026-11-10T20:00:00+07:00",
        page_count: 20,
        cost_usd: 0.08,
        reviewed_items: 0,
        changed_items: 0,
      }),
      run({
        pdf: "/a/sach.pdf",
        kind: "append",
        status: "cancelled",
        started_at: "2026-11-10T21:00:00+07:00",
        page_count: 20,
        cost_usd: 0.01,
        reviewed_items: 0,
        changed_items: 0,
      }),
      run({
        pdf: "/a/sach.pdf",
        kind: "append",
        started_at: "2026-11-11T09:00:00+07:00",
        page_count: 20,
        cost_usd: 0.13,
        review_model: null,
        reviewed_items: 0,
        changed_items: 0,
      }),
    ]);
    expect(s.total).toMatchObject({ runs: 4, failedRuns: 2, pages: 42, unpricedRuns: 0 });
    expect(s.total.usd).toBeCloseTo(0.57, 9);
    expect(s.total.usdPerPage).toBeCloseTo(0.57 / 42, 9);
  });

  it("theo lượt và theo model; lần không biết giá được đếm riêng", () => {
    const s = summarizeRuns([
      run({}),
      run({
        model: "openai/gpt-4o",
        usage: { glossary: pass(null), draft: pass(null), review: zero },
        cost_usd: null,
        page_count: 4,
        reviewed_items: 0,
        changed_items: 0,
      }),
    ]);
    expect(s.passes.map((p) => [p.pass, p.unpricedRuns, p.calls])).toEqual([
      ["glossary", 1, 20],
      ["draft", 1, 20],
      ["review", 0, 10],
    ]);
    expect(s.passes[1].usd).toBeCloseTo(0.1, 9);
    expect(s.passes[2].promptTokens).toBe(10000);
    expect(s.models.map((m) => [m.model, m.runs, m.unpricedRuns, m.pages])).toEqual([
      [M, 1, 0, 16],
      ["openai/gpt-4o", 1, 1, 4],
    ]);
    expect(s.models[1].usdPerPage).toBe(0);
    expect(s.total.unpricedRuns).toBe(1);
  });

  it("lần dùng gói đếm riêng: không phải chưa biết giá, không kéo giá mỗi trang xuống", () => {
    const plan = { ...pass(null), billing: "plan" as const };
    const s = summarizeRuns([
      run({}),
      run({ model: "claude/x", usage: { glossary: plan, draft: plan, review: zero }, cost_usd: null, billing: "plan", page_count: 34 }),
    ]);
    expect(s.total).toMatchObject({ runs: 2, unpricedRuns: 0, planRuns: 1, pages: 50 });
    expect(s.total.usdPerPage).toBeCloseTo(0.27 / 16, 9);
    expect(s.passes.map((p) => [p.pass, p.unpricedRuns, p.planRuns])).toEqual([
      ["glossary", 0, 1],
      ["draft", 0, 1],
      ["review", 0, 0],
    ]);
    expect(s.models.find((m) => m.model === "claude/x")?.usdPerPage).toBeNull();
  });

  it("tỉ lệ đoạn phải sửa là changed_items / reviewed_items; chưa soát thì null", () => {
    const s = summarizeRuns([run({ reviewed_items: 300, changed_items: 45 }), run({ reviewed_items: 100, changed_items: 5 })]);
    expect(s.total.changedRate).toBeCloseTo(50 / 400, 9);
    expect(summarizeRuns([run({ reviewed_items: 0, changed_items: 0, review_model: null })]).total.changedRate).toBeNull();
  });

  it("rỗng và ngày hỏng", () => {
    const empty = summarizeRuns([]);
    expect(empty.total).toMatchObject({ runs: 0, usd: 0, pages: 0, usdPerPage: null, changedRate: null });
    expect(empty.months).toEqual([]);
    const broken = summarizeRuns([run({ started_at: "không phải ngày" })]);
    expect(broken.months).toEqual([]);
    expect(broken.total.runs).toBe(1);
  });
});
