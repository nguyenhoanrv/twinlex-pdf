import { describe, expect, it } from "vitest";
import type { TranslateEvent, TranslateResult } from "../translate/client";
import type { Estimate } from "../translate/estimate";
import {
  activeJob,
  appendPlan,
  emptyQueue,
  type JobOptions,
  MAX_FINISHED,
  mergeEstimates,
  newJobId,
  nextJob,
  pendingFor,
  pendingNonAppendFor,
  pendingPagesFor,
  type QueueAction,
  type QueueState,
  queueReducer,
  waitingCount,
} from "./queue";

const run = (actions: QueueAction[], from: QueueState = emptyQueue) => actions.reduce(queueReducer, from);
const options: JobOptions = { model: null, noReview: false, ignoreCache: false };
const add = (id: string, pdf = `/d/${id}.pdf`): QueueAction => ({ type: "add", id, pdf, outDir: pdf.replace(/\.pdf$/, "-vi"), options });
const rebuild = (id: string, pdf: string): QueueAction => ({ type: "rebuild", id, pdf, outDir: pdf.replace(/\.pdf$/, "-vi"), options });
const result = (pdf: string, cost_usd: number | null = 0.1): TranslateResult => ({
  status: "ok",
  input: pdf,
  out_dir: pdf.replace(/\.pdf$/, "-vi"),
  outputs: [pdf.replace(/\.pdf$/, "-vi/x.vi.mono.pdf")],
  finished_at: "2026-11-24T10:00:00+07:00",
  run_id: "r1",
  run_ids: ["r1"],
  title: null,
  title_vi: null,
  cost_usd,
});
const ev = (id: string, event: TranslateEvent): QueueAction => ({ type: "event", id, event });
const startAll = (id: string): QueueAction[] => [
  { type: "starting", id, now: 1 },
  { type: "started", id },
];
const finishOk = (id: string, pdf: string): QueueAction[] => [
  ev(id, { type: "done", result: result(pdf) }),
  { type: "exit", id, code: 0, cancelled: false },
];
const ids = (q: QueueState) => q.jobs.map((j) => j.id);
const phases = (q: QueueState) => Object.fromEntries(q.jobs.map((j) => [j.id, j.phase]));

describe("hàng đợi: thêm và trùng file", () => {
  it("thêm theo thứ tự, job đầu là job kế", () => {
    const q = run([add("a"), add("b"), add("c")]);
    expect(ids(q)).toEqual(["a", "b", "c"]);
    expect(nextJob(q)?.id).toBe("a");
    expect(activeJob(q)).toBeNull();
    expect(waitingCount(q)).toBe(3);
  });

  it("file đã chờ hoặc đang dịch thì không thêm lần nữa; trùng mã job cũng không", () => {
    const q = run([add("a", "/d/x.pdf"), add("b", "/d/x.pdf")]);
    expect(ids(q)).toEqual(["a"]);
    const running = run([...startAll("a"), add("c", "/d/x.pdf")], q);
    expect(ids(running)).toEqual(["a"]);
    expect(pendingFor(running, "/d/x.pdf")?.id).toBe("a");
    expect(run([add("a", "/d/y.pdf")], q)).toBe(q);
  });

  it("thêm lại file đã dịch xong hay lỗi: lần cũ được thay bằng lần mới", () => {
    const q = run([add("a", "/d/x.pdf"), ...startAll("a"), ...finishOk("a", "/d/x.pdf"), add("b", "/d/x.pdf")]);
    expect(ids(q)).toEqual(["b"]);
    expect(q.jobs[0].phase).toBe("waiting");
  });
});

describe("hàng đợi: chạy lần lượt", () => {
  it("chỉ một job hoạt động; job sau không bắt đầu được khi job trước chưa thoát", () => {
    let q = run([add("a"), add("b"), ...startAll("a")]);
    expect(activeJob(q)?.id).toBe("a");
    expect(nextJob(q)).toBeNull();
    expect(run([{ type: "starting", id: "b" }], q)).toBe(q);
    q = run(finishOk("a", "/d/a.pdf"), q);
    expect(phases(q)).toEqual({ a: "done", b: "waiting" });
    expect(nextJob(q)?.id).toBe("b");
    expect(q.jobs[0].result?.input).toBe("/d/a.pdf");
  });

  it("theo dõi giai đoạn, phần trăm và nhật ký của job đang chạy", () => {
    const lines: QueueAction[] = Array.from({ length: 250 }, (_, i) => ({ type: "stderr", id: "a", line: `dòng ${i}` }));
    const q = run([
      add("a"),
      ...startAll("a"),
      ev("a", { type: "stage", stage: "glossary", message: "Rút thuật ngữ", cost_usd: 0 }),
      ev("a", { type: "progress", stage: "glossary", percent: 40, current: 4, total: 10, message: "", cost_usd: 0.01 }),
      ...lines,
    ]);
    expect(q.jobs[0]).toMatchObject({ phase: "running", stage: "glossary", percent: 40, message: "Rút thuật ngữ", startedAt: 1 });
    expect(q.jobs[0].stderr).toHaveLength(200);
    expect(q.jobs[0].stderr.slice(-1)[0]).toBe("dòng 249");
  });

  it("job chỉ xong khi tiến trình đã thoát sạch; done mà thoát mã khác 0 là lỗi", () => {
    let q = run([add("a"), ...startAll("a"), ev("a", { type: "done", result: result("/d/a.pdf") })]);
    expect(q.jobs[0].phase).toBe("running");
    q = run([{ type: "exit", id: "a", code: 1, cancelled: false }], q);
    expect(q.jobs[0].phase).toBe("error");
    expect(q.jobs[0].error?.message).toContain("mã 1");
  });
});

describe("hàng đợi: lỗi", () => {
  it("job lỗi giữ lỗi và 20 dòng nhật ký cuối để xem, job kế chạy tiếp", () => {
    const lines: QueueAction[] = Array.from({ length: 30 }, (_, i) => ({ type: "stderr", id: "a", line: `dòng ${i}` }));
    const q = run([
      add("a"),
      add("b"),
      ...startAll("a"),
      ...lines,
      ev("a", { type: "error", message: "thiếu key", log_path: "/d/a-vi/run.log" }),
      { type: "exit", id: "a", code: 1, cancelled: false },
    ]);
    expect(q.jobs[0]).toMatchObject({ phase: "error", error: { message: "thiếu key", logPath: "/d/a-vi/run.log" } });
    expect(q.jobs[0].error?.tail).toHaveLength(20);
    expect(q.jobs[0].error?.tail.slice(-1)[0]).toBe("dòng 29");
    expect(nextJob(q)?.id).toBe("b");
  });

  it("thoát không kèm sự kiện cuối, hoặc bị tín hiệu: báo rõ", () => {
    expect(run([add("a"), ...startAll("a"), { type: "exit", id: "a", code: null, cancelled: false }]).jobs[0].error?.message).toContain(
      "tín hiệu",
    );
  });

  it("không spawn được lõi: lỗi, chuyển sang job kế", () => {
    const q = run([
      add("a"),
      add("b"),
      { type: "starting", id: "a" },
      { type: "start_failed", id: "a", message: "Không tìm thấy lõi dịch" },
    ]);
    expect(q.jobs[0]).toMatchObject({ phase: "error", error: { message: "Không tìm thấy lõi dịch" } });
    expect(nextJob(q)?.id).toBe("b");
  });
});

describe("hàng đợi: bỏ và hủy", () => {
  it("bỏ file đang chờ hay đã kết thúc; không bỏ được file đang dịch", () => {
    let q = run([add("a"), add("b"), add("c"), ...startAll("a")]);
    q = run([{ type: "remove", id: "b" }], q);
    expect(ids(q)).toEqual(["a", "c"]);
    expect(run([{ type: "remove", id: "a" }], q)).toBe(q);
    q = run([...finishOk("a", "/d/a.pdf"), { type: "remove", id: "a" }], q);
    expect(ids(q)).toEqual(["c"]);
    expect(run([{ type: "remove", id: "khong-co" }], q)).toBe(q);
  });

  it("hủy file đang dịch: chờ tiến trình thoát rồi mới sang file kế", () => {
    let q = run([add("a"), add("b"), ...startAll("a"), { type: "cancel", id: "a" }]);
    expect(phases(q)).toEqual({ a: "cancelling", b: "waiting" });
    expect(nextJob(q)).toBeNull();
    q = run(
      [
        ev("a", { type: "error", message: "Đã hủy", log_path: null, cancelled: true }),
        { type: "exit", id: "a", code: 130, cancelled: true },
      ],
      q,
    );
    expect(phases(q)).toEqual({ a: "cancelled", b: "waiting" });
    expect(q.jobs[0].error).toBeNull();
    expect(nextJob(q)?.id).toBe("b");
  });

  it("hủy file đang chờ thì bỏ nó; hủy lúc lõi chưa kịp chạy thì là đã hủy, không phải lỗi", () => {
    expect(ids(run([add("a"), add("b"), { type: "cancel", id: "b" }]))).toEqual(["a"]);
    const q = run([
      add("a"),
      { type: "starting", id: "a" },
      { type: "cancel", id: "a" },
      { type: "start_failed", id: "a", message: "Đã hủy" },
    ]);
    expect(q.jobs[0].phase).toBe("cancelled");
    expect(run([{ type: "cancel", id: "a" }], q)).toBe(q);
  });
});

describe("hàng đợi: dựng lại", () => {
  it("chen lên đầu: chạy ngay sau file đang dịch, trước các file chờ", () => {
    const q = run([add("a"), add("b"), add("c"), ...startAll("a"), rebuild("r", "/d/doc.pdf")]);
    expect(ids(q)).toEqual(["a", "r", "b", "c"]);
    expect(q.jobs[1].kind).toBe("rebuild");
    expect(nextJob(run(finishOk("a", "/d/a.pdf"), q))?.id).toBe("r");
  });

  it("hai lần dựng lại của hai tài liệu: theo thứ tự bấm, cả hai trước các file chờ", () => {
    const q = run([add("a"), add("b"), ...startAll("a"), rebuild("r1", "/d/x.pdf"), rebuild("r2", "/d/y.pdf")]);
    expect(ids(q)).toEqual(["a", "r1", "r2", "b"]);
  });

  it("không có gì đang chạy: dựng lại chạy ngay", () => {
    const q = run([rebuild("r", "/d/x.pdf")]);
    expect(nextJob(q)?.id).toBe("r");
    const withWaiting = run([add("a"), rebuild("r", "/d/x.pdf")]);
    expect(nextJob(withWaiting)?.id).toBe("r");
  });

  it("nhiều lần dựng lại cùng tài liệu được gộp, kể cả khi đã có lần dịch chờ; lần đang chạy đã đọc chỗ sửa nên bấm nữa thì xếp một lần mới", () => {
    let q = run([add("a"), ...startAll("a"), rebuild("r1", "/d/x.pdf"), rebuild("r2", "/d/x.pdf")]);
    expect(ids(q)).toEqual(["a", "r1"]);
    q = run([...finishOk("a", "/d/a.pdf"), ...startAll("r1"), rebuild("r3", "/d/x.pdf"), rebuild("r4", "/d/x.pdf")], q);
    expect(ids(q)).toEqual(["a", "r1", "r3"]);
    const translating = run([add("t", "/d/x.pdf"), rebuild("r", "/d/x.pdf")]);
    expect(ids(translating)).toEqual(["t"]);
  });

  it("dựng lại xong rồi bấm lần nữa: lần mới thay lần cũ", () => {
    const q = run([rebuild("r1", "/d/x.pdf"), ...startAll("r1"), ...finishOk("r1", "/d/x.pdf"), rebuild("r2", "/d/x.pdf")]);
    expect(ids(q)).toEqual(["r2"]);
  });
});

describe("hàng đợi: sự kiện lạc", () => {
  it("sự kiện, nhật ký và exit của job không hoạt động bị bỏ qua", () => {
    const q = run([add("a"), add("b"), ...startAll("a")]);
    for (const stray of [
      ev("b", { type: "stage", stage: "translate", message: "lạ", cost_usd: 0 }),
      ev("khong-co", { type: "done", result: result("/d/z.pdf") }),
      { type: "stderr", id: "b", line: "lạ" } as QueueAction,
      { type: "exit", id: "b", code: 0, cancelled: false } as QueueAction,
      { type: "started", id: "b" } as QueueAction,
      { type: "start_failed", id: "b", message: "x" } as QueueAction,
    ]) {
      expect(queueReducer(q, stray)).toBe(q);
    }
  });

  it("sự kiện đến muộn của job đã kết thúc không đổi kết quả của nó", () => {
    const q = run([add("a"), ...startAll("a"), ...finishOk("a", "/d/a.pdf")]);
    expect(
      run([ev("a", { type: "error", message: "muộn", log_path: null }), { type: "exit", id: "a", code: 1, cancelled: false }], q),
    ).toBe(q);
  });
});

describe("hàng đợi: giới hạn và mã job", () => {
  it(`giữ tối đa ${MAX_FINISHED} job đã kết thúc, bỏ cái cũ nhất`, () => {
    let q = emptyQueue;
    for (let i = 0; i < MAX_FINISHED + 5; i++) q = run([add(`a${i}`), ...startAll(`a${i}`), ...finishOk(`a${i}`, `/d/a${i}.pdf`)], q);
    q = run([add("moi")], q);
    expect(q.jobs.filter((j) => j.phase === "done")).toHaveLength(MAX_FINISHED);
    expect(q.jobs[0].id).toBe("a5");
    expect(q.jobs.slice(-1)[0]?.id).toBe("moi");
  });

  it("mã job khác nhau và hợp lệ với Rust", () => {
    const set = new Set(Array.from({ length: 200 }, newJobId));
    expect(set.size).toBe(200);
    for (const id of set) expect(id).toMatch(/^[A-Za-z0-9_-]{1,100}$/);
  });

  it("hàng đợi bắt đầu rỗng (không giữ lại sau khi tắt app)", () => {
    expect(emptyQueue.jobs).toEqual([]);
  });
});

describe("hàng đợi: dịch thêm", () => {
  const append = (id: string, pdf: string, pages: string, numPages = 634): QueueAction => ({
    type: "append",
    id,
    pdf,
    outDir: pdf.replace(/\.pdf$/, "-vi"),
    pages,
    numPages,
    options,
  });
  const book = "/d/book.pdf";

  it("job dịch thêm mang dải trang chụp lúc xếp hàng; job dịch thường không có dải trang", () => {
    const q = run([append("a", book, "21-42"), add("b", "/d/other.pdf")]);
    expect(q.jobs.map((j) => [j.kind, j.pages, j.numPages])).toEqual([
      ["append", "21-42", 634],
      ["translate", null, null],
    ]);
    expect(appendPlan(q, book)).toBe("merge");
    expect(appendPlan(q, "/d/other.pdf")).toBe("queue");
    expect(pendingPagesFor(q, book).map((j) => j.id)).toEqual(["a"]);
    expect(pendingPagesFor(q, "/d/other.pdf")).toEqual([]);
  });

  it("dịch thêm gặp dịch thêm đang chờ: hợp hai tập trang vào job đó, không thêm job", () => {
    const q = run([append("a", book, "21-42"), append("b", book, "43-62"), append("c", book, "100,50-55")]);
    expect(ids(q)).toEqual(["a"]);
    expect(q.jobs[0].pages).toBe("21-62,100");
    expect(run([append("a", book, "1")], q)).toBe(q);
  });

  it("dịch thêm gặp job đang chạy của cùng tài liệu: xếp job mới sau nó; sau đó dịch thêm nữa thì hợp vào job chờ đó", () => {
    let q = run([append("a", book, "21-42"), ...startAll("a"), append("b", book, "43-62")]);
    expect(ids(q)).toEqual(["a", "b"]);
    expect(phases(q)).toEqual({ a: "running", b: "waiting" });
    expect(appendPlan(q, book)).toBe("merge");
    q = run([append("c", book, "63-80")], q);
    expect(ids(q)).toEqual(["a", "b"]);
    expect(q.jobs[1].pages).toBe("43-80");
    expect(run(finishOk("a", book), q).jobs[0].phase).toBe("done");
    expect(nextJob(run(finishOk("a", book), q))?.id).toBe("b");
  });

  it("dịch thêm gặp dịch thường hay dựng lại đang chờ: xếp sau, không gộp", () => {
    const q1 = run([add("t", book), append("a", book, "21-42")]);
    expect(q1.jobs.map((j) => [j.id, j.kind])).toEqual([
      ["t", "translate"],
      ["a", "append"],
    ]);
    const q2 = run([rebuild("r", book), append("a", book, "21-42")]);
    expect(q2.jobs.map((j) => [j.id, j.kind])).toEqual([
      ["r", "rebuild"],
      ["a", "append"],
    ]);
  });

  it("dịch thêm không thay job dịch thêm đã kết thúc của cùng tài liệu ở lại danh sách: lần cũ được thay", () => {
    const q = run([append("a", book, "21-42"), ...startAll("a"), ...finishOk("a", book), append("b", book, "43-62")]);
    expect(ids(q)).toEqual(["b"]);
  });

  it("dựng lại không bị nuốt bởi job dịch thêm: xếp sau job dịch thêm cuối cùng của tài liệu, dù chờ hay đang chạy", () => {
    const waiting = run([add("x", "/d/x.pdf"), append("a", book, "21-42"), rebuild("r", book)]);
    expect(ids(waiting)).toEqual(["x", "a", "r"]);
    expect(waiting.jobs[2].kind).toBe("rebuild");
    expect(pendingNonAppendFor(waiting, book)?.id).toBe("r");
    const running = run([append("a", book, "21-42"), add("x", "/d/x.pdf"), ...startAll("a"), rebuild("r", book)]);
    expect(ids(running)).toEqual(["a", "r", "x"]);
    expect(phases(running)).toEqual({ a: "running", r: "waiting", x: "waiting" });
    // then append again: the new append job is queued after the rebuild (not merged into the running job)
    const again = run([append("b", book, "43-62")], running);
    expect(ids(again)).toEqual(["a", "r", "x", "b"]);
    // a second rebuild merges into the pending rebuild
    expect(run([rebuild("r2", book)], again)).toBe(again);
    // and the rebuild always stays after every pending or running append job of the document
    const two = run([append("a", book, "21-42"), ...startAll("a"), append("b", book, "43-62"), rebuild("r", book)]);
    expect(ids(two)).toEqual(["a", "b", "r"]);
  });

  it("dựng lại vẫn gộp vào dịch thường đang chờ hay chạy; dịch thường bị từ chối khi đang có dịch thêm", () => {
    const t = run([add("t", book), rebuild("r", book)]);
    expect(ids(t)).toEqual(["t"]);
    const a = run([append("a", book, "21-42"), add("t", book)]);
    expect(ids(a)).toEqual(["a"]);
    expect(pendingFor(a, book)?.id).toBe("a");
  });

  it("dịch thường có thể mang dải trang riêng (dịch lại các trang đã dịch của cuốn sách)", () => {
    const q = run([{ type: "add", id: "t", pdf: book, outDir: "/d/custom-vi", pages: "21-62", options }]);
    expect(q.jobs[0]).toMatchObject({ kind: "translate", pages: "21-62", outDir: "/d/custom-vi" });
  });
});

describe("hàng đợi: lựa chọn, chi phí, mốc từng bước", () => {
  const est = (pages: number, usd: number | null): Estimate => ({
    pages,
    chars: pages * 1000,
    usd,
    seconds: pages * 10,
    steps: { ocr: null, glossary: pages, translate: pages * 8, map: pages },
    rough: false,
    imagePages: 0,
    runs: 2,
  });
  const chosen: JobOptions = { model: "openai/gpt-4o", noReview: true, ignoreCache: true };

  it("job giữ lựa chọn và ước tính lúc xếp hàng", () => {
    const q = run([{ type: "add", id: "a", pdf: "/d/a.pdf", outDir: "/d/a-vi", pages: "1-3", options: chosen, estimate: est(3, 0.05) }]);
    expect(q.jobs[0]).toMatchObject({ options: chosen, pages: "1-3", estimate: { pages: 3, usd: 0.05 }, costUsd: 0, stageStartedAt: {} });
  });

  it("tiền đã tốn theo cost_usd của sự kiện, không giảm; null khi không biết giá; lúc xong là cost_usd của kết quả", () => {
    let q = run([
      add("a"),
      ...startAll("a"),
      ev("a", { type: "stage", stage: "glossary", message: "", cost_usd: 0 }),
      ev("a", { type: "progress", stage: "glossary", percent: 50, current: 1, total: 2, message: "", cost_usd: 0.02 }),
    ]);
    expect(q.jobs[0].costUsd).toBe(0.02);
    q = run([ev("a", { type: "progress", stage: "glossary", percent: 60, current: 1, total: 2, message: "", cost_usd: 0.01 })], q);
    expect(q.jobs[0].costUsd).toBe(0.02);
    q = run([ev("a", { type: "stage", stage: "translate", message: "", cost_usd: 0.05 }), ...finishOk("a", "/d/a.pdf")], q);
    expect(q.jobs[0]).toMatchObject({ phase: "done", costUsd: 0.1 });
    const unknown = run([
      add("b"),
      ...startAll("b"),
      ev("b", { type: "progress", stage: "translate", percent: 5, current: null, total: null, message: "", cost_usd: null }),
    ]);
    expect(unknown.jobs[0].costUsd).toBeNull();
  });

  it("lần lỗi giữ số tiền đã tốn tới lúc dừng", () => {
    const q = run([
      add("a"),
      ...startAll("a"),
      ev("a", { type: "progress", stage: "translate", percent: 30, current: null, total: null, message: "", cost_usd: 0.07 }),
      ev("a", { type: "error", message: "lỗi mạng", log_path: null }),
      { type: "exit", id: "a", code: 1, cancelled: false },
    ]);
    expect(q.jobs[0]).toMatchObject({ phase: "error", costUsd: 0.07 });
  });

  it("ghi mốc bắt đầu của từng bước một lần, theo sự kiện đầu tiên của bước đó", () => {
    const q = run([
      add("a"),
      ...startAll("a"),
      { type: "event", id: "a", now: 100, event: { type: "stage", stage: "glossary", message: "", cost_usd: 0 } },
      {
        type: "event",
        id: "a",
        now: 150,
        event: { type: "progress", stage: "glossary", percent: 50, current: 1, total: 2, message: "", cost_usd: 0 },
      },
      {
        type: "event",
        id: "a",
        now: 400,
        event: { type: "progress", stage: "translate", percent: 1, current: null, total: null, message: "", cost_usd: 0 },
      },
      { type: "event", id: "a", now: 500, event: { type: "stage", stage: "translate", message: "", cost_usd: 0 } },
    ]);
    expect(q.jobs[0].stageStartedAt).toEqual({ glossary: 100, translate: 400 });
  });

  it("restore đặt job đang chờ đã bỏ lại đúng chỗ cũ; không đặt lại khi tài liệu đã có job khác", () => {
    const q = run([add("a"), add("b"), add("c"), ...startAll("a")]);
    const removed = q.jobs[1];
    const without = run([{ type: "remove", id: "b" }], q);
    const back = run([{ type: "restore", job: removed, index: 1 }], without);
    expect(ids(back)).toEqual(["a", "b", "c"]);
    expect(back.jobs[1]).toBe(removed);
    expect(run([{ type: "restore", job: removed, index: 1 }], back)).toBe(back);
    const readded = run([add("b2", "/d/b.pdf")], without);
    expect(run([{ type: "restore", job: removed, index: 1 }], readded)).toBe(readded);
    expect(ids(run([{ type: "restore", job: removed, index: 99 }], without))).toEqual(["a", "c", "b"]);
  });

  it("retry xếp lại job lỗi cùng loại, cùng lựa chọn và trang, không bỏ cache; job xong hay đang chạy thì không", () => {
    const failed = run([
      {
        type: "append",
        id: "a",
        pdf: "/d/book.pdf",
        outDir: "/d/book-vi",
        pages: "43-62",
        numPages: 634,
        options: chosen,
        estimate: est(20, 0.3),
      },
      ...startAll("a"),
      { type: "exit", id: "a", code: 1, cancelled: false },
    ]);
    const again = run([{ type: "retry", id: "r", job: failed.jobs[0] }], failed);
    expect(ids(again)).toEqual(["r"]);
    expect(again.jobs[0]).toMatchObject({
      kind: "append",
      phase: "waiting",
      pages: "43-62",
      numPages: 634,
      options: { ...chosen, ignoreCache: false },
      estimate: { pages: 20 },
    });
    const rb = run([rebuild("x", "/d/x.pdf"), ...startAll("x"), { type: "exit", id: "x", code: null, cancelled: true }]);
    expect(run([{ type: "retry", id: "y", job: rb.jobs[0] }], rb).jobs.map((j) => [j.id, j.kind])).toEqual([["y", "rebuild"]]);
    const tr = run([add("t"), ...startAll("t"), { type: "exit", id: "t", code: 1, cancelled: false }]);
    expect(run([{ type: "retry", id: "t2", job: tr.jobs[0] }], tr).jobs[0]).toMatchObject({ id: "t2", kind: "translate" });
    const done = run([add("d"), ...startAll("d"), ...finishOk("d", "/d/d.pdf")]);
    expect(run([{ type: "retry", id: "d2", job: done.jobs[0] }], done)).toBe(done);
  });

  it("retry với model khác: đổi model, nhớ các model đã dùng, bỏ ước tính tiền của model cũ; cùng model thì giữ nguyên", () => {
    const start = run([
      {
        type: "add",
        id: "a",
        pdf: "/d/a.pdf",
        outDir: "/d/a-vi",
        options: { ...options, model: "cu/x" },
        estimate: { pages: 1, usd: 0.5, seconds: 60, rough: true } as Estimate,
      },
      { type: "starting", id: "a" },
      { type: "event", id: "a", event: { type: "error", message: "hết lượt", log_path: null, code: "plan_limit" } },
      { type: "exit", id: "a", code: 1, cancelled: false },
    ]);
    expect(start.jobs[0].error).toMatchObject({ message: "hết lượt", code: "plan_limit" });
    const first = start.jobs[0].options.model!;
    const second = run([{ type: "retry", id: "b", job: start.jobs[0], model: "moi/x" }], start).jobs[0];
    expect(second).toMatchObject({ options: { model: "moi/x" }, earlierModels: [first], estimate: { usd: null } });
    const failed = { ...second, phase: "error" as const };
    expect(run([{ type: "retry", id: "c", job: failed }], { jobs: [failed] }).jobs[0]).toMatchObject({
      options: { model: "moi/x" },
      earlierModels: [first],
    });
    expect(run([{ type: "retry", id: "d", job: failed, model: first }], { jobs: [failed] }).jobs[0]).toMatchObject({
      options: { model: first },
      earlierModels: [first, "moi/x"],
    });
    const same = run([{ type: "retry", id: "e", job: start.jobs[0], model: first }], start).jobs[0];
    expect(same.estimate?.usd).toBe(0.5);
    expect(same).not.toHaveProperty("earlierModels");
  });

  it("retry giữ ngôn ngữ nguồn người dùng đã chọn", () => {
    const ja: JobOptions = { ...options, sourceLang: "ja" };
    const failed = run([
      { type: "add", id: "j", pdf: "/d/j.pdf", outDir: "/d/j-vi", options: ja },
      ...startAll("j"),
      { type: "exit", id: "j", code: 1, cancelled: false },
    ]);
    const again = run([{ type: "retry", id: "j2", job: failed.jobs[0] }], failed);
    expect(again.jobs[0]?.options.sourceLang).toBe("ja");
    expect(again.jobs[0]?.options.ignoreCache).toBe(false);
  });

  it("dịch lại trang: chỉ gộp khi chế độ dịch lại khớp hoặc một bên không dịch lại; job gộp mang chế độ của bên có", () => {
    const book = "/d/book.pdf";
    const a = (id: string, pages: string, retranslate: JobOptions["retranslate"]): QueueAction => ({
      type: "append",
      id,
      pdf: book,
      outDir: "/d/book-vi",
      pages,
      numPages: 634,
      options: { ...options, retranslate },
    });
    let q = run([a("a", "21-30", null), a("b", "5-6", "reuse")]);
    expect(ids(q)).toEqual(["a"]);
    expect(q.jobs[0]).toMatchObject({ pages: "5-6,21-30", options: { retranslate: "reuse" } });
    expect(appendPlan(q, book, "fresh")).toBe("queue");
    q = run([a("c", "7", "fresh"), a("d", "40", null), a("e", "8", "fresh")], q);
    expect(q.jobs.map((j) => [j.id, j.pages, j.options.retranslate])).toEqual([
      ["a", "5-6,21-30,40", "reuse"],
      ["c", "7-8", "fresh"],
    ]);
    const failed = run([...startAll("c"), { type: "exit", id: "c", code: 1, cancelled: false }], q);
    const again = run([{ type: "retry", id: "c2", job: failed.jobs.find((j) => j.id === "c")! }], failed);
    expect(again.jobs.find((j) => j.id === "c2")?.options.retranslate).toBe("fresh");
  });

  it("gộp hai lần dịch thêm thì cộng ước tính; thiếu một bên thì không có ước tính", () => {
    const book = "/d/book.pdf";
    const a = (id: string, pages: string, e: Estimate | null): QueueAction => ({
      type: "append",
      id,
      pdf: book,
      outDir: "/d/book-vi",
      pages,
      numPages: 634,
      options,
      estimate: e,
    });
    const q = run([a("a", "21-30", est(10, 0.1)), a("b", "41-45", est(5, null))]);
    expect(q.jobs[0].estimate).toMatchObject({
      pages: 15,
      chars: 15000,
      usd: null,
      seconds: 150,
      steps: { glossary: 15, translate: 120, ocr: null },
    });
    expect(run([a("c", "50", null)], q).jobs[0].estimate).toBeNull();
    expect(mergeEstimates(est(1, 0.01), est(2, 0.02))?.usd).toBeCloseTo(0.03, 9);
  });
});
