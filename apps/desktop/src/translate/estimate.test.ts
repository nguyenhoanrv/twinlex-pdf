import { describe, expect, it } from "vitest";
import { emptySet, fromRanges } from "../pdf/page-set";
import {
  DEFAULT_SECONDS_PER_CHAR,
  DEFAULT_USD_PER_CHAR,
  estimate,
  estimateWords,
  formatEstimate,
  IMAGE_PAGE_CHARS,
  JA_DEFAULTS,
  learnable,
  ROUGH_NOTE,
  wallSeconds,
  wordsOf,
} from "./estimate";
import type { RunRecord } from "./sidecar";

const flat = (n: number) => () => n;
const pages = fromRanges([[1, 10]]);
const M = "openrouter/deepseek/deepseek-chat";
const zero = { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 };

/** One runs.jsonl line: `seconds` is the real duration from started_at to finished_at. */
const run = (over: Partial<RunRecord> & { seconds?: number } = {}): RunRecord => {
  const { seconds = 600, ...rest } = over;
  const start = Date.parse("2026-11-20T10:00:00+07:00");
  return {
    pdf: "/a.pdf",
    out_dir: "/a-vi",
    run_id: "r",
    kind: "translate",
    status: "ok",
    started_at: new Date(start).toISOString(),
    finished_at: new Date(start + seconds * 1000).toISOString(),
    model: M,
    review_model: M,
    pages: "1-20",
    page_count: 20,
    chars: 20000,
    usage: { glossary: zero, draft: zero, review: zero },
    cost_usd: 0.6,
    timing: { ocr_s: null, glossary_s: 40, translate_s: 500, map_s: 20 },
    reviewed_items: 0,
    changed_items: 0,
    ...rest,
  };
};

describe("wallSeconds", () => {
  it("không tính thời gian tải lần đầu, để lần sau không bị ước lượng quá lâu", () => {
    expect(wallSeconds(run({ seconds: 600 }))).toBe(600);
    expect(wallSeconds(run({ seconds: 600, download_s: 480.5 }))).toBe(119.5);
    expect(wallSeconds(run({ finished_at: "hỏng" }))).toBeNull();
  });
});

describe("wordsOf", () => {
  it("cộng số chữ, đếm trang ảnh như một trang trung bình; còn trang chưa đếm thì null", () => {
    expect(
      wordsOf(
        fromRanges([
          [1, 3],
          [10, 10],
        ]),
        flat(1000),
      ),
    ).toEqual({ chars: 4000, imagePages: 0 });
    expect(wordsOf(fromRanges([[1, 3]]), (p) => (p === 2 ? null : 1000))).toBeNull();
    expect(wordsOf(emptySet, flat(1000))).toEqual({ chars: 0, imagePages: 0 });
    expect(wordsOf(fromRanges([[1, 2]]), (p) => (p === 1 ? 5000 : 3))).toEqual({ chars: 5000 + IMAGE_PAGE_CHARS, imagePages: 1 });
  });
});

describe("estimate: có lịch sử cùng model", () => {
  it("học tiền và thời gian theo chữ từ các lần chạy cùng model, cùng chế độ soát, của mọi bài", () => {
    const history = [run({ chars: 20000, cost_usd: 0.6, seconds: 600 }), run({ pdf: "/b.pdf", chars: 10000, cost_usd: 0.2, seconds: 300 })];
    const e = estimate({ pages, chars: flat(1000), history, model: M, review: true })!;
    expect(e).toMatchObject({ pages: 10, chars: 10000, rough: false, imagePages: 0, runs: 2 });
    expect(e.usd).toBeCloseTo(10000 * (0.8 / 30000), 9);
    expect(e.seconds).toBeCloseTo(10000 * (900 / 30000), 6);
    // twice the characters means twice the money and time
    const double = estimate({ pages, chars: flat(2000), history, model: M, review: true })!;
    expect(double.usd! / e.usd!).toBeCloseTo(2, 9);
  });

  it("ước tính từng bước từ timing; OCR chỉ có khi có trang ảnh và tính theo trang", () => {
    const history = [
      run({ timing: { ocr_s: 60, glossary_s: 40, translate_s: 500, map_s: 20 } }),
      run({ timing: { ocr_s: null, glossary_s: 20, translate_s: 300, map_s: null } }),
    ];
    const e = estimate({ pages, chars: flat(1000), history, model: M, review: true })!;
    expect(e.steps!.glossary).toBeCloseTo(10000 * (60 / 40000), 6);
    expect(e.steps!.translate).toBeCloseTo(10000 * (800 / 40000), 6);
    expect(e.steps!.map).toBeCloseTo(10000 * (20 / 20000), 6);
    expect(e.steps!.ocr).toBeNull();
    const scanned = estimate({ pages, chars: (p) => (p <= 4 ? 0 : 1000), history, model: M, review: true })!;
    expect(scanned.imagePages).toBe(4);
    expect(scanned.steps!.ocr).toBeCloseTo(4 * (60 / 20), 6);
  });

  it("bỏ lần dựng lại, lần lỗi hay bị hủy, model khác và chế độ soát khác", () => {
    const history = [
      run({ kind: "rebuild", cost_usd: 0.001 }),
      run({ status: "error", cost_usd: 0.05 }),
      run({ status: "cancelled" }),
      run({ model: "openai/gpt-4o", cost_usd: 9 }),
      run({ review_model: null, cost_usd: 0.3 }),
      run({ kind: "append", chars: 10000, cost_usd: 0.3, seconds: 300 }),
    ];
    expect(history.filter((r) => learnable(r, M, true)).map((r) => r.kind)).toEqual(["append"]);
    const e = estimate({ pages, chars: flat(1000), history, model: M, review: true })!;
    expect(e.runs).toBe(1);
    expect(e.usd).toBeCloseTo(10000 * (0.3 / 10000), 9);
    const noReview = estimate({ pages, chars: flat(1000), history, model: M, review: false })!;
    expect(noReview.usd).toBeCloseTo(10000 * (0.3 / 20000), 9);
  });

  it("không lần nào có giá thì usd là null; lần không có giá bị bỏ khỏi phép tính tiền", () => {
    const none = estimate({ pages, chars: flat(1000), history: [run({ cost_usd: null })], model: M, review: true })!;
    expect(none.usd).toBeNull();
    expect(none.rough).toBe(false);
    expect(formatEstimate(none)).toContain("chưa biết giá");
    const mixed = estimate({
      pages,
      chars: flat(1000),
      history: [run({ cost_usd: null }), run({ chars: 10000, cost_usd: 0.2 })],
      model: M,
      review: true,
    })!;
    expect(mixed.usd).toBeCloseTo(10000 * (0.2 / 10000), 9);
  });
});

describe("estimate: chưa có lịch sử", () => {
  it("dùng hệ số đo từ bài BERT và đánh dấu thô", () => {
    for (const history of [[], [run({ model: "khac" })], [run({ review_model: null })]]) {
      const e = estimate({ pages, chars: flat(1000), history, model: M, review: true })!;
      expect(e).toMatchObject({ rough: true, runs: 0, steps: null });
      expect(e.usd).toBeCloseTo(10000 * DEFAULT_USD_PER_CHAR, 9);
      expect(e.seconds).toBeCloseTo(10000 * DEFAULT_SECONDS_PER_CHAR, 6);
    }
    // the default must give exactly the measured BERT cost: 62,710 characters → 0.2734 USD, 5.1 minutes
    const bert = estimate({ pages: fromRanges([[1, 16]]), chars: flat(62710 / 16), history: [], model: M, review: true })!;
    expect(bert.usd).toBeCloseTo(0.2734, 3);
    expect(bert.seconds / 60).toBeCloseTo(5.1, 2);
    expect(formatEstimate(bert)).toContain(ROUGH_NOTE);
  });

  it("đang đếm chữ thì null", () => {
    expect(estimate({ pages, chars: () => null, history: [run()], model: M, review: true })).toBeNull();
  });
});

describe("estimate: trang ảnh", () => {
  it("trang ảnh được đếm và ghi là tính thô", () => {
    const e = estimate({ pages, chars: (p) => (p === 11 || p === 3 ? 0 : 1000), history: [run()], model: M, review: true })!;
    expect(e.imagePages).toBe(1);
    expect(e.chars).toBe(9000 + IMAGE_PAGE_CHARS);
    expect(formatEstimate(e)).toContain("có trang ảnh");
  });
});

describe("ước tính cho model của gói", () => {
  it("ghi tên gói thay cho tiền, có hay không có lịch sử; vẫn ước tính thời gian", () => {
    const model = "claude/claude-x";
    const input = { pages, chars: flat(1000), review: true, model };
    const fresh = estimate({ ...input, history: [] });
    expect(fresh).toMatchObject({ usd: null, plan: "Claude" });
    const known = estimate({ ...input, history: [run({ model, review_model: model, cost_usd: null })] });
    expect(known).toMatchObject({ usd: null, plan: "Claude" });
    expect(formatEstimate(known!)).toMatch(/^10 trang · dùng gói Claude · khoảng \d+ phút/);
    expect(estimate({ ...input, model: M, history: [] })?.plan).toBeNull();
  });
});

describe("formatEstimate", () => {
  it('dạng "34 trang · khoảng 0,45 USD · khoảng 6 phút"', () => {
    expect(formatEstimate({ pages: 34, usd: 0.449, seconds: 360, rough: false, imagePages: 0 })).toBe(
      "34 trang · khoảng 0,45 USD · khoảng 6 phút",
    );
    expect(formatEstimate({ pages: 2, usd: 0.004, seconds: 30, rough: false, imagePages: 0 })).toBe(
      "2 trang · khoảng dưới 0,01 USD · dưới 2 phút",
    );
    expect(formatEstimate({ pages: 2, usd: 0.004, seconds: 30, rough: true, imagePages: 1 })).toBe(
      `2 trang · khoảng dưới 0,01 USD · dưới 2 phút (${ROUGH_NOTE}; có trang ảnh, tính thô)`,
    );
  });
});

describe("estimateWords: ước tính cho số chữ đếm sẵn (các đoạn gọi lại LLM khi dựng lại)", () => {
  it("cùng hệ số với estimate", () => {
    const history = [run({ chars: 10000, cost_usd: 0.1, seconds: 100 })];
    const byPages = estimate({ pages, chars: flat(1000), history, model: M, review: true })!;
    const byWords = estimateWords(10, { chars: 10000, imagePages: 0 }, { history, model: M, review: true });
    expect(byWords).toEqual(byPages);
  });

  it("chưa có lịch sử: hệ số mặc định, ghi ước tính thô", () => {
    const e = estimateWords(2, { chars: 500, imagePages: 0 }, { history: [], model: null, review: true });
    expect(e).toMatchObject({
      pages: 2,
      chars: 500,
      rough: true,
      usd: 500 * DEFAULT_USD_PER_CHAR,
      seconds: 500 * DEFAULT_SECONDS_PER_CHAR,
    });
  });
});

describe("estimate theo ngôn ngữ nguồn", () => {
  it("chưa có lịch sử tiếng Nhật: hệ số tiếng Nhật đo ở spike, thô", () => {
    const ja = estimate({ pages, chars: flat(3200), history: [], model: M, review: true, sourceLang: "ja" })!;
    expect(ja.rough).toBe(true);
    expect(ja.usd).toBeCloseTo(32000 * JA_DEFAULTS.usdPerChar, 9);
    expect(ja.usd! / 10).toBeCloseTo(0.0154, 3); // about 0.015 USD per page (measured on the 2026-11-27 run)
    expect(ja.seconds).toBeCloseTo(32000 * JA_DEFAULTS.secondsPerChar, 6);
  });

  it("lịch sử tiếng Anh không làm hệ số cho tiếng Nhật và ngược lại (dòng cũ không có source_lang là tiếng Anh)", () => {
    const en = run({ cost_usd: 0.6 });
    const ja = run({ source_lang: "ja", cost_usd: 1.2 });
    expect(learnable(en, M, true, "en")).toBe(true);
    expect(learnable(en, M, true, "ja")).toBe(false);
    expect(learnable(ja, M, true, "ja")).toBe(true);
    expect(learnable(ja, M, true)).toBe(false);
    const forJa = estimate({ pages, chars: flat(2000), history: [en, ja], model: M, review: true, sourceLang: "ja" })!;
    expect(forJa.rough).toBe(false);
    expect(forJa.runs).toBe(1);
    expect(forJa.usd).toBeCloseTo(20000 * (1.2 / 20000), 9);
    expect(estimate({ pages, chars: flat(2000), history: [ja], model: M, review: true })!.rough).toBe(true);
  });

  it("trang ảnh tiếng Nhật tính theo IMAGE_PAGE_CHARS riêng", () => {
    expect(wordsOf(fromRanges([[1, 2]]), flat(0), "ja")).toEqual({ chars: 2 * JA_DEFAULTS.imagePageChars, imagePages: 2 });
    expect(wordsOf(fromRanges([[1, 2]]), flat(0))).toEqual({ chars: 2 * IMAGE_PAGE_CHARS, imagePages: 2 });
  });
});
