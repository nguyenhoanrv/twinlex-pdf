import { describe, expect, it } from "vitest";
import { emptyQueue, type QueueAction, type QueueState, queueReducer } from "../state/queue";
import type { RecentView } from "../translate/client";
import type { RunRecord } from "../translate/sidecar";
import { continueReading, docView, formatUsd, type LibraryFilter, matchesFilter, matchesQuery, monthTiles, readAt } from "./library-model";

const recent = (pdf: string, over: Partial<RecentView> = {}): RecentView => ({
  pdf,
  out_dir: pdf.replace(/\.pdf$/, "-vi"),
  date: "2026-11-20T10:00:00+07:00",
  total_pages: 16,
  model: "openai/stub",
  pages: null,
  status: "ok",
  opened_at: "2026-11-20T10:00:00+07:00",
  last_page: null,
  last_read_at: null,
  title: null,
  title_vi: null,
  pdf_exists: true,
  outputs_exist: true,
  ...over,
});
const options = { model: null, noReview: false, ignoreCache: false };
const queueOf = (actions: QueueAction[]): QueueState => actions.reduce(queueReducer, emptyQueue);

describe("trạng thái của bài suy từ mục thư viện và hàng đợi", () => {
  const queue = queueOf([
    { type: "add", id: "run", pdf: "/a/dang.pdf", outDir: "/a/dang-vi", options },
    { type: "add", id: "wait", pdf: "/a/cho.pdf", outDir: "/a/cho-vi", options },
    { type: "starting", id: "run" },
  ]);
  const cases: [RecentView, string, string][] = [
    [recent("/a/xong.pdf"), "done", "Đã dịch"],
    [recent("/a/mot-phan.pdf", { pages: "1-12", total_pages: 40 }), "partial", "Đã dịch trang 1–12"],
    [recent("/a/het.pdf", { pages: "1-16" }), "done", "Đã dịch"],
    [recent("/a/moi.pdf", { status: "new", outputs_exist: false }), "new", "Chưa dịch"],
    [recent("/a/cho.pdf", { status: "new", outputs_exist: false }), "waiting", "Đang chờ dịch"],
    [recent("/a/dang.pdf", { status: "new", outputs_exist: false }), "running", "Đang dịch"],
    [recent("/a/loi.pdf", { status: "error", outputs_exist: false }), "error", "Lỗi"],
    [recent("/a/cu.pdf", { status: "needs_retranslate" }), "needs_retranslate", "Cần dịch lại"],
    [recent("/a/mat.pdf", { pdf_exists: false, outputs_exist: false }), "missing_pdf", "Không thấy file gốc"],
    [recent("/a/thieu.pdf", { outputs_exist: false }), "missing_outputs", "Thiếu file kết quả"],
  ];
  it.each(cases)("%s", (r, status, label) => {
    const v = docView(r, queue);
    expect(v.status).toBe(status);
    expect(v.label).toBe(label);
  });

  it("lần dịch đầu hỏng trong hàng đợi thì mục chưa dịch là Lỗi", () => {
    const failed = queueOf([
      { type: "add", id: "e", pdf: "/a/moi.pdf", outDir: "/a/moi-vi", options },
      { type: "starting", id: "e" },
      { type: "start_failed", id: "e", message: "x" },
    ]);
    expect(docView(recent("/a/moi.pdf", { status: "new" }), failed).status).toBe("error");
  });

  it("tên: title_vi, rồi title, rồi tên file", () => {
    expect(docView(recent("/a/x.pdf", { title: "BERT", title_vi: "BERT: tiền huấn luyện" }), emptyQueue).title).toBe(
      "BERT: tiền huấn luyện",
    );
    expect(docView(recent("/a/x.pdf", { title: "BERT" }), emptyQueue).title).toBe("BERT");
    expect(docView(recent("/a/x.pdf"), emptyQueue).title).toBe("x.pdf");
  });

  const views = cases.map(([r]) => docView(r, queue));
  const reading = docView(recent("/a/doc-do.pdf", { last_page: 5 }), emptyQueue);
  const finished = docView(recent("/a/doc-het.pdf", { last_page: 16 }), emptyQueue);
  const pick = (f: LibraryFilter) => [...views, reading, finished].filter((d) => matchesFilter(d, f)).map((d) => d.recent.pdf);

  it("năm bộ lọc", () => {
    expect(pick("all")).toHaveLength(12);
    expect(pick("reading")).toEqual(["/a/doc-do.pdf"]);
    expect(pick("done")).toEqual(["/a/xong.pdf", "/a/mot-phan.pdf", "/a/het.pdf", "/a/doc-do.pdf", "/a/doc-het.pdf"]);
    expect(pick("new")).toEqual(["/a/moi.pdf", "/a/cho.pdf", "/a/dang.pdf"]);
    expect(pick("issue")).toEqual(["/a/loi.pdf", "/a/cu.pdf", "/a/mat.pdf", "/a/thieu.pdf"]);
  });

  it("tìm theo tên bài hoặc tác giả, không phân biệt dấu và hoa thường", () => {
    const d = docView(recent("/a/paper.pdf", { title: "Attention Is All You Need", title_vi: "Chỉ cần cơ chế chú ý" }), emptyQueue);
    expect(matchesQuery(d, "CHU Y")).toBe(true);
    expect(matchesQuery(d, "attention need")).toBe(true);
    expect(matchesQuery(d, "paper")).toBe(true);
    expect(matchesQuery(d, "vaswani")).toBe(false);
    expect(matchesQuery(d, "vaswani", "Ashish Vaswani, Noam Shazeer")).toBe(true);
    expect(matchesQuery(docView(recent("/a/Đường đi.pdf"), emptyQueue), "duong")).toBe(true);
    expect(matchesQuery(d, "  ")).toBe(true);
  });
});

describe("Đọc tiếp và ô tóm tắt", () => {
  it("tối đa ba bài đang đọc dở, đọc gần nhất trước; bỏ bài đã đọc hết và bài mất file", () => {
    const rs = [
      recent("/a/1.pdf", { last_page: 2, last_read_at: "2026-11-20T10:00:00+07:00" }),
      recent("/a/2.pdf", { last_page: 3, last_read_at: "2026-11-23T10:00:00+07:00" }),
      recent("/a/3.pdf", { last_page: 4, last_read_at: "2026-11-22T10:00:00+07:00" }),
      recent("/a/4.pdf", { last_page: 5, last_read_at: "2026-11-21T10:00:00+07:00" }),
      recent("/a/het.pdf", { last_page: 16, last_read_at: "2026-11-24T10:00:00+07:00" }),
      recent("/a/mat.pdf", { last_page: 2, last_read_at: "2026-11-24T11:00:00+07:00", pdf_exists: false }),
    ];
    expect(continueReading(rs).map((r) => r.pdf)).toEqual(["/a/2.pdf", "/a/3.pdf", "/a/4.pdf"]);
  });

  it("đọc lúc …", () => {
    const now = new Date(2026, 10, 24, 15, 0);
    expect(readAt(new Date(2026, 10, 24, 9, 5).toISOString(), now)).toMatch(/^lúc 09:05 hôm nay$/);
    expect(readAt(new Date(2026, 10, 23, 9, 5).toISOString(), now)).toBe("hôm qua");
    expect(readAt(new Date(2026, 10, 2).toISOString(), now)).toBe("ngày 2/11");
    expect(readAt(null, now)).toBe("");
  });

  const run = (over: Partial<RunRecord>): RunRecord => ({
    pdf: "/a/a.pdf",
    out_dir: "/a/a-vi",
    run_id: "r",
    kind: "translate",
    status: "ok",
    started_at: "2026-11-10T10:00:00+07:00",
    finished_at: "2026-11-10T10:05:00+07:00",
    model: "m",
    review_model: "m",
    pages: "1-10",
    page_count: 10,
    chars: 1000,
    usage: {
      glossary: { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 },
      draft: { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 },
      review: { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 },
    },
    cost_usd: 0.2,
    timing: { ocr_s: null, glossary_s: 1, translate_s: 2, map_s: 1 },
    reviewed_items: 0,
    changed_items: 0,
    ...over,
  });

  it("chi phí tháng này so với tháng trước, trang tháng này kèm chi phí mỗi trang, số bài đang đọc dở", () => {
    const runs = [
      run({}),
      run({ pdf: "/a/b.pdf", page_count: 6, cost_usd: 0.1 }),
      run({ pdf: "/a/b.pdf", kind: "rebuild", page_count: 6, cost_usd: 0.05 }),
      run({ status: "cancelled", page_count: 4, cost_usd: 0.05 }),
      run({ started_at: "2026-10-30T10:00:00+07:00", cost_usd: 0.6 }),
      run({ started_at: "2026-09-30T10:00:00+07:00", cost_usd: 9 }),
    ];
    const tiles = monthTiles(runs, [recent("/a/a.pdf", { last_page: 3 }), recent("/a/b.pdf")], new Date(2026, 10, 24));
    expect(tiles.month).toBe("2026-11");
    expect(tiles.previousMonth).toBe("2026-10");
    expect(tiles.current.usd).toBeCloseTo(0.4);
    expect(tiles.current.pages).toBe(16);
    expect(tiles.current.docs).toBe(2);
    expect(tiles.current.usdPerPage).toBeCloseTo(0.4 / 16);
    expect(tiles.previous.usd).toBeCloseTo(0.6);
    expect(tiles.reading).toBe(1);
    const january = monthTiles([], [], new Date(2027, 0, 5));
    expect(january.previousMonth).toBe("2026-12");
    expect(january.current.usdPerPage).toBeNull();
  });

  it("định dạng tiền", () => {
    expect(formatUsd(0.2734)).toBe("0,27 USD");
    expect(formatUsd(0.0016)).toBe("0,0016 USD");
    expect(formatUsd(null)).toBe("chưa biết giá");
  });
});
