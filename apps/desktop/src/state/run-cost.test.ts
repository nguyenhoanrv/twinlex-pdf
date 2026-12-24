import { describe, expect, it } from "vitest";
import type { ProxyStats, TranslateResult } from "../translate/client";
import { costRows, costText, formatDuration, formatUsd, paragraphSources, summarizeCost } from "./run-cost";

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

describe("summarizeCost", () => {
  it("summarizes a full result with money, tokens and time", () => {
    expect(summarizeCost(full)).toBe("≈ 0,042 USD · 182.345 token vào / 61.020 ra · 6 phút 12 giây");
  });

  it("says the price is unknown when cost_usd is null but keeps the tokens", () => {
    const s = summarizeCost({ ...full, cost_usd: null, cost_note: "không biết giá" });
    expect(s).toContain("chưa rõ giá");
    expect(s).toContain("182.345 token vào");
  });

  it("treats a result with usage but no cost_usd as unknown price", () => {
    const { cost_usd: _drop, ...older } = full;
    expect(summarizeCost(older)).toMatch(/^chưa rõ giá · 182\.345 token/);
  });

  it("names the plan and the tokens instead of a price when a plan paid", () => {
    const usage = Object.fromEntries(Object.entries(full.usage!).map(([k, u]) => [k, { ...u, cost_usd: null, billing: "plan" as const }]));
    const plan: TranslateResult = {
      ...full,
      usage,
      cost_usd: null,
      billing: "plan",
      model: "claude/claude-x",
      models: ["claude/claude-x", "zai/glm"],
    };
    expect(summarizeCost(plan)).toBe("dùng gói Claude · 182.345 token vào / 61.020 ra · 6 phút 12 giây");
    expect(costText(plan)).toBe("dùng gói Claude · 243.365 token");
    expect(costText({ ...plan, model: undefined })).toContain("dùng gói đang có");
    const rows = JSON.stringify(costRows(plan));
    expect(rows).toContain("theo gói");
    expect(rows).toContain("claude/claude-x, zai/glm");
    expect(rows).not.toMatch(/USD|chưa rõ giá/);
  });

  it("is empty when there is no usage", () => {
    expect(summarizeCost(base)).toBe("");
    expect(costRows(base)).toEqual([]);
  });
});

describe("costRows", () => {
  it("has one row per pass and the timing lines", () => {
    const rows = costRows(full);
    expect(rows.map((r) => r.label)).toEqual(["Thuật ngữ", "Nháp", "Soát", "Thời gian lượt 0", "Thời gian dịch và soát", "Tổng thời gian"]);
    expect(rows[1].value).toBe("80.000 vào · 30.000 ra · 100 lần gọi · 0,021 USD");
  });

  it("has no review row for --no-review", () => {
    const { review: _drop, ...usage } = full.usage!;
    expect(costRows({ ...full, usage }).map((r) => r.label)).not.toContain("Soát");
    const skipped = { ...full, usage: { ...full.usage!, review: { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 } } };
    expect(costRows(skipped).map((r) => r.label)).not.toContain("Soát");
  });

  it("marks a pass without a known price", () => {
    const rows = costRows({ ...full, usage: { draft: { prompt_tokens: 1, completion_tokens: 1, calls: 1, cost_usd: null } } });
    expect(rows[0].value).toContain("chưa rõ giá");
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
    const rows = costRows(rebuild);
    expect(rows[0]).toEqual({ label: "Nguồn của đoạn", value: "2 sửa tay · 1.234 bộ nhớ dịch · 0 gọi LLM" });
    expect(rows.slice(-1)[0]?.label).toBe("Tổng thời gian");
  });

  it("không có proxy_stats (lần chạy lỗi): không có dòng", () => {
    expect(paragraphSources(base)).toBe("");
    expect(costRows(base)).toEqual([]);
  });
});
