import { describe, expect, it } from "vitest";
import { ParagraphMap } from "../pdf/parmap";
import type { TranslateEvent, TranslateResult } from "../translate/client";
import type { ParagraphRecord } from "../translate/sidecar";
import type { QueueAction } from "./queue";
import { type Action, type AppState, docJob, docWaiting, editsLocked, initialState, reducer } from "./store";

const run = (actions: Action[], from: AppState = initialState) => actions.reduce(reducer, from);
const q = (action: QueueAction): Action => ({ type: "queue", action });
const result = (pdf = "/a/b.pdf", extra: Partial<TranslateResult> = {}): TranslateResult => {
  const dir = pdf.replace(/\.pdf$/, "-vi");
  const stem = pdf
    .split("/")
    .pop()!
    .replace(/\.pdf$/, "");
  return {
    status: "ok",
    input: pdf,
    out_dir: dir,
    outputs: [`${dir}/${stem}.vi.mono.pdf`],
    finished_at: "2026-11-21T10:00:00+07:00",
    run_id: "r1",
    run_ids: ["r1"],
    title: null,
    title_vi: null,
    ...extra,
  };
};
const ev = (id: string, event: TranslateEvent) => q({ type: "event", id, event });
const begin = (id: string, pdf = "/a/b.pdf", kind: "add" | "rebuild" = "add"): Action[] => [
  q(
    kind === "add"
      ? { type: "add", id, pdf, outDir: pdf.replace(/\.pdf$/, "-vi"), options: { model: null, noReview: false, ignoreCache: false } }
      : { type: "rebuild", id, pdf, outDir: pdf.replace(/\.pdf$/, "-vi"), options: { model: null, noReview: false, ignoreCache: false } },
  ),
  q({ type: "starting", id }),
  q({ type: "started", id }),
];
const succeed = (id: string, r: TranslateResult): Action[] => [
  ev(id, { type: "done", result: r }),
  q({ type: "exit", id, code: 0, cancelled: false }),
];
const opened: Action[] = [{ type: "open_doc", path: "/a/b.pdf" }];

describe("reducer: job của tài liệu đang mở", () => {
  it("theo dõi giai đoạn và phần trăm qua docJob", () => {
    const s = run([
      ...opened,
      ...begin("j1"),
      ev("j1", { type: "stage", stage: "glossary", message: "", cost_usd: 0 }),
      ev("j1", { type: "progress", stage: "glossary", percent: 40, current: 4, total: 10, message: "", cost_usd: 0 }),
    ]);
    expect(docJob(s)).toMatchObject({ phase: "running", stage: "glossary", percent: 40 });
    expect(editsLocked(s)).toBe(true);
  });

  it("mở bản dịch chỉ khi tiến trình đã thoát sạch", () => {
    const afterDone = run([...opened, ...begin("j1"), ev("j1", { type: "done", result: result() })]);
    expect(afterDone.translation).toBeNull();
    const s = reducer(afterDone, q({ type: "exit", id: "j1", code: 0, cancelled: false }));
    expect(docJob(s)).toBeNull();
    expect(editsLocked(s)).toBe(false);
    expect(s.translation).toMatchObject({ mono: "/a/b-vi/b.vi.mono.pdf", date: "2026-11-21T10:00:00+07:00" });
  });

  it("báo lỗi của lõi kèm 20 dòng nhật ký cuối", () => {
    const lines: Action[] = Array.from({ length: 30 }, (_, i) => q({ type: "stderr", id: "j1", line: `dòng ${i}` }));
    const s = run([
      ...opened,
      ...begin("j1"),
      ...lines,
      ev("j1", { type: "error", message: "thiếu key", log_path: "/a/b-vi/run.log" }),
      q({ type: "exit", id: "j1", code: 1, cancelled: false }),
    ]);
    expect(s.error).toMatchObject({ message: "thiếu key", logPath: "/a/b-vi/run.log" });
    expect(s.error?.tail).toHaveLength(20);
    expect(s.error?.tail[19]).toBe("dòng 29");
  });

  it("người dùng dừng: thông báo, không phải lỗi", () => {
    const s = run([
      ...opened,
      ...begin("j1"),
      q({ type: "cancel", id: "j1" }),
      ev("j1", { type: "error", message: "Đã hủy", log_path: null, cancelled: true }),
      q({ type: "exit", id: "j1", code: 130, cancelled: true }),
    ]);
    expect(s.error).toBeNull();
    expect(s.notice).toContain("dừng");
  });

  it("thoát không có sự kiện cuối: giải thích", () => {
    expect(run([...opened, ...begin("j1"), q({ type: "exit", id: "j1", code: 1, cancelled: false })]).error?.message).toContain(
      "thoát bất ngờ",
    );
  });

  it("exit lạc khi không có job: không đổi gì", () => {
    expect(reducer(initialState, q({ type: "exit", id: "x", code: 0, cancelled: false }))).toBe(initialState);
  });

  it("bắt đầu job của tài liệu này thì xóa lỗi và thông báo cũ", () => {
    const s = run([...opened, { type: "set_error", message: "cũ" }, { type: "set_notice", message: "cũ" }, ...begin("j1")]);
    expect(s.error).toBeNull();
    expect(s.notice).toBeNull();
  });
});

describe("reducer: tách job khỏi tài liệu đang mở", () => {
  it("mở tài liệu khác không đụng tới hàng đợi; job xong cho tài liệu không mở không thay bản dịch đang đọc", () => {
    let s = run([...opened, ...succeed("x", result()), ...begin("j1"), ...succeed("j1", result())]);
    const reading = s.translation;
    s = run(
      [
        { type: "open_doc", path: "/c/d.pdf" },
        { type: "translation_found", path: "/c/d.pdf", mono: "/c/d-vi/d.vi.mono.pdf", result: result("/c/d.pdf"), date: "t" },
      ],
      s,
    );
    expect(s.translation?.mono).toBe("/c/d-vi/d.vi.mono.pdf");
    s = run(
      [
        ...begin("j2", "/e/f.pdf"),
        ev("j2", { type: "progress", stage: "translate", percent: 50, current: null, total: null, message: "", cost_usd: 0 }),
      ],
      s,
    );
    expect(docJob(s)).toBeNull();
    const queue = s.queue;
    s = run([{ type: "open_doc", path: "/a/b.pdf" }], s);
    expect(s.queue).toBe(queue);
    s = run(
      [
        { type: "open_doc", path: "/c/d.pdf" },
        { type: "translation_found", path: "/c/d.pdf", mono: "/c/d-vi/d.vi.mono.pdf", result: result("/c/d.pdf"), date: "t" },
        ...succeed("j2", result("/e/f.pdf")),
      ],
      s,
    );
    expect(s.translation?.mono).toBe("/c/d-vi/d.vi.mono.pdf");
    expect(s.queue.jobs.find((j) => j.id === "j2")?.phase).toBe("done");
    expect(s.error).toBeNull();
    expect(reading).not.toBeNull();
  });

  it("job nền lỗi không hiện thành lỗi của tài liệu đang đọc; lỗi nằm trong hàng đợi", () => {
    const s = run([
      ...opened,
      ...begin("j1", "/e/f.pdf"),
      ev("j1", { type: "error", message: "hỏng", log_path: null }),
      q({ type: "exit", id: "j1", code: 1, cancelled: false }),
    ]);
    expect(s.error).toBeNull();
    expect(s.queue.jobs[0].error?.message).toBe("hỏng");
  });

  it("đang chờ trong hàng đợi thì docWaiting có job, docJob chưa", () => {
    const s = run([
      ...opened,
      ...begin("j0", "/e/f.pdf"),
      q({ type: "add", id: "j1", pdf: "/a/b.pdf", outDir: "/a/b-vi", options: { model: null, noReview: false, ignoreCache: false } }),
    ]);
    expect(docJob(s)).toBeNull();
    expect(docWaiting(s)?.id).toBe("j1");
  });

  it("kết quả dò bản dịch đến muộn không đè bản vừa dịch xong", () => {
    const s = run([
      ...opened,
      ...begin("j1"),
      ...succeed("j1", result("/a/b.pdf", { finished_at: "mới" })),
      { type: "translation_found", path: "/a/b.pdf", mono: "cũ", result: result(), date: "cũ" },
    ]);
    expect(s.translation?.date).toBe("mới");
  });

  it("đóng tài liệu: về thư viện, hàng đợi chạy tiếp", () => {
    const s = run([...opened, ...begin("j1"), { type: "close_doc" }]);
    expect(s.doc).toBeNull();
    expect(s.translation).toBeNull();
    expect(s.queue.jobs[0].phase).toBe("running");
  });
});

describe("reducer: dựng lại", () => {
  const prev = result("/a/b.pdf", { finished_at: "lần 1" });
  const base: Action[] = [
    ...opened,
    { type: "translation_found", path: "/a/b.pdf", mono: "/a/b-vi/b.vi.mono.pdf", result: prev, date: "lần 1" },
  ];

  it("trong lúc dựng lại vẫn đọc bản cũ; xong thì bản dịch mới (ngày mới) thay vào", () => {
    let s = run([...base, ...begin("r1", "/a/b.pdf", "rebuild")]);
    expect(s.translation?.date).toBe("lần 1");
    expect(docJob(s)?.kind).toBe("rebuild");
    expect(editsLocked(s)).toBe(false); // the core read the edits when it started; new ones wait for the next rebuild
    s = run(
      succeed(
        "r1",
        result("/a/b.pdf", { finished_at: "lần 2", rebuild: true, override_rejected: [{ id: "p1", reason: "số khác chữ nguồn" }] }),
      ),
      s,
    );
    expect(s.translation?.date).toBe("lần 2");
    expect(s.translation?.result.override_rejected).toHaveLength(1);
    expect(editsLocked(s)).toBe(false);
  });

  it("dựng lại xong: bản đồ đoạn cũ được giữ nhưng chờ đọc lại, không bị coi là bản đồ của bản mới", () => {
    const old = { file: { book_rev: 1, paragraphs: [] } } as unknown as ParagraphMap;
    let s = run([...base, { type: "parmap_loading", outDir: prev.out_dir }, { type: "parmap_loaded", outDir: prev.out_dir, map: old }]);
    expect(s.parmap.status).toBe("ready");
    s = run([...begin("r1", "/a/b.pdf", "rebuild"), ...succeed("r1", result("/a/b.pdf", { finished_at: "lần 2", book_rev: 2 }))], s);
    expect(s.translation?.result.book_rev).toBe(2);
    expect(s.parmap).toMatchObject({ status: "loading", map: old });
  });

  it("dựng lại hỏng: bản cũ còn nguyên, báo rõ", () => {
    const s = run([
      ...base,
      ...begin("r1", "/a/b.pdf", "rebuild"),
      ev("r1", { type: "error", message: "2 request lỗi", log_path: null }),
      q({ type: "exit", id: "r1", code: 1, cancelled: false }),
    ]);
    expect(s.translation?.date).toBe("lần 1");
    expect(s.error?.message).toContain("Dựng lại không thành công: 2 request lỗi");
    expect(s.error?.message).toContain("Bản dịch cũ vẫn còn nguyên");
  });

  it("dựng lại bị hủy: bản cũ còn nguyên", () => {
    const s = run([
      ...base,
      ...begin("r1", "/a/b.pdf", "rebuild"),
      q({ type: "cancel", id: "r1" }),
      q({ type: "exit", id: "r1", code: 130, cancelled: true }),
    ]);
    expect(s.translation?.date).toBe("lần 1");
    expect(s.notice).toContain("Bản dịch cũ vẫn còn nguyên");
    expect(s.error).toBeNull();
  });

  it("bản đồ mới của cùng thư mục giữ bản đồ cũ làm `previous` để bám lại highlight", () => {
    const rec = (dst: string): ParagraphRecord => ({
      id: "p1",
      page: 1,
      kind: "body",
      src_box: [0, 0, 1, 1],
      dst_boxes: [[0, 0, 1, 1]],
      src_text: "a",
      dst_text: dst,
      source_key: "k",
      src_raw: "a",
      dst_raw: dst,
    });
    const oldMap = new ParagraphMap({ version: 1, source_pdf: "b.pdf", run_started_at: "1", paragraphs: [rec("cũ")] });
    const newMap = new ParagraphMap({ version: 1, source_pdf: "b.pdf", run_started_at: "2", paragraphs: [rec("mới")] });
    let s = run([...base, { type: "parmap_loading", outDir: "/a/b-vi" }, { type: "parmap_loaded", outDir: "/a/b-vi", map: oldMap }]);
    expect(s.parmap.previous).toBeNull();
    s = run(
      [
        ...begin("r1", "/a/b.pdf", "rebuild"),
        ...succeed("r1", result("/a/b.pdf", { finished_at: "lần 2" })),
        { type: "parmap_loading", outDir: "/a/b-vi" },
      ],
      s,
    );
    expect(s.parmap.map).toBe(oldMap);
    s = run([{ type: "parmap_loaded", outDir: "/a/b-vi", map: newMap }], s);
    expect(s.parmap.map).toBe(newMap);
    expect(s.parmap.previous).toBe(oldMap);
  });
});
