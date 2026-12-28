import { describe, expect, it } from "vitest";
import type { ProxyStats, TranslateResult } from "../translate/client";
import { costText, formatDuration, formatUsd, paragraphSources } from "./run-cost";

const base: TranslateResult = {
  status: "ok",
  input: "/a/b.pdf",
  out_dir: "/a/b-vi",
  outputs: [],
  finished_at: "2026-11-24T10:00:00+07:00",
  run_id: "r1",
  run_ids: ["r1"],
  title: null,
  title_vi: null,
};
const stats = (over: Partial<ProxyStats> = {}): ProxyStats => ({
  requests: 0,
  reviewed: 0,
  changed: 0,
  rejected: 0,
  passthrough: 0,
  errors: 0,
  override: 0,
  memory: 0,
  resume: 0,
  llm_items: 0,
  reviewed_items: 0,
  changed_items: 0,
  ...over,
});
const full: TranslateResult = {
  ...base,
  elapsed_s: 372,
  cost_usd: 0.042,
  timing: { glossary_s: 40, translate_s: 330 },
  usage: {
    glossary: { prompt_tokens: 30000, completion_tokens: 2000, calls: 10, cost_usd: 0.009 },
    draft: { prompt_tokens: 80000, completion_tokens: 30000, calls: 100, cost_usd: 0.021 },
    review: { prompt_tokens: 72345, completion_tokens: 29020, calls: 100, cost_usd: 0.012 },
  },
};

describe("costText", () => {
  it("shows the money, or says the price is unknown when there is none", () => {
    expect(costText(full)).toBe("≈ 0,042 USD");
    expect(costText({ ...full, cost_usd: null })).toBe("chưa rõ giá");
    const { cost_usd: _drop, ...older } = full;
    expect(costText(older)).toBe("chưa rõ giá");
  });

  it("names the plan and the tokens instead of a price when a plan paid", () => {
    const plan: TranslateResult = { ...full, cost_usd: null, billing: "plan", model: "claude/claude-x" };
    expect(costText(plan)).toBe("dùng gói Claude · 243.365 token");
    expect(costText({ ...plan, model: undefined })).toContain("dùng gói đang có");
  });
});

describe("formatting", () => {
  it("formats small money and durations", () => {
    expect(formatUsd(0.0004)).toBe("< 0,001 USD");
    expect(formatUsd(0.0012)).toBe("0,001 USD");
    expect(formatUsd(1.2345)).toBe("1,235 USD");
    expect(formatDuration(45)).toBe("45 giây");
    expect(formatDuration(120)).toBe("2 phút");
    expect(formatDuration(3720)).toBe("1 giờ 2 phút");
  });
});

describe("paragraphSources", () => {
  it("đếm nguồn của đoạn khi lõi có proxy_stats, kể cả lần dựng lại không có lời gọi nào", () => {
    const rebuild: TranslateResult = {
      ...base,
      rebuild: true,
      usage: { draft: { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 } },
      proxy_stats: stats({ override: 2, memory: 1234, llm_items: 0 }),
      elapsed_s: 40,
    };
    expect(paragraphSources(rebuild)).toBe("2 sửa tay · 1.234 bộ nhớ dịch · 0 gọi LLM");
  });

  it("không có proxy_stats (lần chạy lỗi): không có dòng", () => {
    expect(paragraphSources(base)).toBe("");
  });
});
