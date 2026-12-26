// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { last } from "./test-utils";

const invoke = vi.fn(async (cmd: string, _args?: unknown): Promise<unknown> => (cmd === "list_recents" ? [] : undefined));
vi.mock("@tauri-apps/api/core", () => ({ invoke: (cmd: string, args?: unknown) => invoke(cmd, args) }));
const pickFile = vi.hoisted(() => vi.fn(async (): Promise<string | null> => null));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: pickFile }));
vi.mock("@tauri-apps/plugin-fs", () => ({ stat: vi.fn(), readFile: vi.fn() }));
vi.mock("@tauri-apps/plugin-store", () => ({ load: vi.fn() }));

import type { Controller, RemovedJob } from "../state/controller";
import { emptyQueue, type QueueAction, type QueueState, queueReducer } from "../state/queue";
import { type AppState, initialState } from "../state/store";
import { createToasts, type ToastData } from "../state/toasts";
import type { RecentView, TranslateEvent } from "../translate/client";
import type { Estimate } from "../translate/estimate";
import type { Cover, CoverLoader } from "./doc-cover";
import fresh from "./fixtures/progress-fresh.jsonl?raw";
import { LibraryScreen } from "./library-screen";
import { STOP_ARM_MS } from "./queue-item";
import { useJobToasts } from "./use-job-toasts";

class SeenAtOnce {
  constructor(private readonly cb: (entries: { isIntersecting: boolean }[]) => void) {}
  observe() {
    this.cb([{ isIntersecting: true }]);
  }
  disconnect() {}
}
beforeEach(() => vi.stubGlobal("IntersectionObserver", SeenAtOnce));
const openUrl = vi.hoisted(() => vi.fn(async (_url: string) => undefined));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl }));

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  invoke.mockClear();
});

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
const options = { model: "openai/cu", noReview: true, ignoreCache: true };
const queueOf = (actions: QueueAction[]): QueueState => actions.reduce(queueReducer, emptyQueue);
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

/** A job being translated after part of a real event stream (up to when the translate step starts translating segments). */
function runningQueue(): QueueState {
  let q = queueOf([
    { type: "add", id: "run", pdf: "/a/bert.pdf", outDir: "/a/bert-vi", options, estimate },
    { type: "add", id: "wait", pdf: "/a/cho.pdf", outDir: "/a/cho-vi", options },
    { type: "add", id: "wait2", pdf: "/a/cho2.pdf", outDir: "/a/cho2-vi", options },
    { type: "starting", id: "run", now: 0 },
    { type: "started", id: "run" },
  ]);
  for (const line of fresh
    .trim()
    .split("\n")
    .map((l) => JSON.parse(l) as { t: number; event: TranslateEvent })) {
    q = queueReducer(q, { type: "event", id: "run", event: line.event, now: line.t * 1000 });
    if (line.event.type === "progress" && line.event.message === "Translate Paragraphs") break;
  }
  return q;
}

function fakeToasts() {
  const shown: { message: string; data: ToastData; error: boolean }[] = [];
  const toasts = createToasts({
    show: (message, data) => (shown.push({ message, data, error: false }), data.id),
    error: (message, data) => (shown.push({ message, data, error: true }), data.id),
    dismiss: () => undefined,
  });
  return { toasts, shown };
}

function fakeController(state: Partial<AppState>): Controller {
  const async = () => vi.fn(async () => undefined);
  return {
    state: { ...initialState, settingsLoaded: true, ...state },
    dispatch: vi.fn(),
    flushAll: vi.fn(async () => undefined),
    pickPdf: async(),
    forgetRecent: async(),
    openPdf: vi.fn(),
    openOrAdd: async(),
    translate: vi.fn(async () => false),
    appendPages: vi.fn(async () => false),
    translateFiles: vi.fn(async () => 0),
    rebuild: async(),
    cancelJob: vi.fn(async (id: string): Promise<RemovedJob | null> => {
      const jobs = state.queue?.jobs ?? [];
      const index = jobs.findIndex((j) => j.id === id);
      return index >= 0 && jobs[index].phase === "waiting" ? { job: jobs[index], index } : null;
    }),
    removeJob: vi.fn((id: string): RemovedJob | null => {
      const jobs = state.queue?.jobs ?? [];
      const index = jobs.findIndex((j) => j.id === id);
      return index >= 0 ? { job: jobs[index], index } : null;
    }),
    restoreJob: vi.fn(() => true),
    retryJob: vi.fn(),
    reportPage: vi.fn(),
    refreshRunStats: async(),
    cancel: async(),
    closeDoc: vi.fn(),
    changeSettings: vi.fn(),
    pickCore: async(),
    recheckCore: async(),
    recheckEnv: async(),
    exportNotes: vi.fn(async () => null),
    notes: null,
    chat: null,
    overrides: null,
    userGlossary: null,
    baseline: null,
  };
}

const okCovers = (byPdf: Record<string, Cover> = {}): CoverLoader => ({
  load: vi.fn(async (pdf: string) => byPdf[pdf] ?? { status: "ok" as const, url: `blob:${pdf}`, author: null }),
  peek: () => undefined,
});

function setup(state: Partial<AppState>, covers: CoverLoader = okCovers()) {
  const controller = fakeController(state);
  const t = fakeToasts();
  const props = { onTranslate: vi.fn(), onTranslateMany: vi.fn(), onSettings: vi.fn(), onShowLog: vi.fn() };
  render(<LibraryScreen controller={controller} covers={covers} toasts={t.toasts} {...props} />);
  return { controller, props, ...t };
}

const docNames = () =>
  within(screen.getByRole("list", { name: "Tài liệu" }))
    .queryAllByRole("listitem")
    .map((li) => li.querySelector("[title]")?.textContent);

describe("màn Thư viện", () => {
  it("thư viện trống: khung kéo thả và Mở PDF", () => {
    const { controller } = setup({});
    expect(screen.getByText("Thư viện còn trống")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Mở PDF" }));
    expect(controller.pickPdf).toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: "Xóa bộ lọc" })).toBeNull();
  });

  const recents = [
    recent("/a/bert.pdf", {
      title: "BERT",
      title_vi: "BERT: tiền huấn luyện",
      opened_at: "2026-11-23T10:00:00+07:00",
      last_page: 4,
      last_read_at: "2026-11-24T09:00:00+07:00",
    }),
    recent("/a/Đường đi.pdf", { status: "new", outputs_exist: false, total_pages: null }),
    recent("/a/mat.pdf", { pdf_exists: false, outputs_exist: false, opened_at: "2026-11-19T10:00:00+07:00" }),
  ];

  it("kệ: tên, trạng thái; lọc kèm số bài, tìm không dấu, Xem tất cả", async () => {
    setup({ recents });
    await act(async () => undefined);
    expect(docNames()).toEqual(["BERT: tiền huấn luyện", "Đường đi.pdf", "mat.pdf"]);
    const grid = screen.getByRole("list", { name: "Tài liệu" });
    expect(within(grid).getByText("Đã dịch")).toBeTruthy();
    expect(within(grid).getByText("Chưa dịch")).toBeTruthy();
    expect(within(grid).getByText("Không thấy file gốc")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Không mở được mat.pdf" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /^Cần xử lý/ }));
    expect(docNames()).toEqual(["mat.pdf"]);
    fireEvent.click(screen.getByRole("button", { name: /^Chưa dịch/ }));
    expect(docNames()).toEqual(["Đường đi.pdf"]);
    fireEvent.click(screen.getByRole("button", { name: /^Tất cả/ }));
    fireEvent.change(screen.getByRole("searchbox", { name: "Tìm bài hoặc tác giả" }), { target: { value: "TIEN HUAN" } });
    expect(docNames()).toEqual(["BERT: tiền huấn luyện"]);
    fireEvent.change(screen.getByRole("searchbox", { name: "Tìm bài hoặc tác giả" }), { target: { value: "không có" } });
    expect(screen.getByText("Không có bài nào khớp")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Xem tất cả" }));
    expect(docNames()).toHaveLength(3);
  });

  it("khối đọc tiếp nêu bài đang đọc dở và mở đúng bài", async () => {
    const { controller } = setup({ recents });
    await act(async () => undefined);
    const hero = within(screen.getByRole("region", { name: "Đang đọc dở" }));
    fireEvent.click(hero.getByRole("button", { name: "Đọc tiếp BERT: tiền huấn luyện, trang 4" }));
    expect(controller.openPdf).toHaveBeenCalledWith("/a/bert.pdf");
  });

  it("thứ tự đã chọn được nhớ; kho lưu trữ hỏng giá trị thì về Đọc gần nhất", async () => {
    window.localStorage.setItem("twinlex.library-sort", "name");
    setup({ recents });
    await act(async () => undefined);
    expect(docNames()).toEqual(["BERT: tiền huấn luyện", "Đường đi.pdf", "mat.pdf"]);
    expect(screen.getByRole("combobox", { name: "Sắp xếp kệ sách" }).textContent).toContain("Tên");
    window.localStorage.clear();
  });

  it("Tìm lại file gốc: có bản dịch thì xong; không có thì hỏi rồi mới thêm như bài chưa dịch", async () => {
    pickFile.mockResolvedValue("/b/mat.pdf");
    invoke.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "relink_recent") return (args as { untranslated: boolean }).untranslated ? "done" : "no_translation";
      return cmd === "list_recents" ? [] : undefined;
    });
    const { controller, shown } = setup({ recents });
    await act(async () => undefined);
    fireEvent.click(screen.getByRole("button", { name: "Thao tác với mat.pdf" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Tìm lại file gốc…" }));
    await act(async () => undefined);
    expect(invoke).toHaveBeenCalledWith("relink_recent", { oldPdf: "/a/mat.pdf", newPdf: "/b/mat.pdf", untranslated: false });
    expect(shown).toHaveLength(0);
    fireEvent.click(await screen.findByRole("button", { name: "Thêm như bài chưa dịch" }));
    await act(async () => undefined);
    expect(invoke).toHaveBeenCalledWith("relink_recent", { oldPdf: "/a/mat.pdf", newPdf: "/b/mat.pdf", untranslated: true });
    expect(controller.dispatch).toHaveBeenCalledWith({ type: "recents_loaded", recents: [] });
    expect(last(shown).message).toBe("Đã trỏ tới mat.pdf.");
  });

  it("bìa: PDF lỗi hay quá cỡ hiện ô chữ, không chặn các bìa khác; tác giả từ metadata tìm được", async () => {
    const covers = okCovers({
      "/a/bert.pdf": { status: "ok", url: "blob:bert", author: "Jacob Devlin" },
      "/a/Đường đi.pdf": { status: "failed" },
      "/a/mat.pdf": { status: "too_big" },
    });
    setup({ recents }, covers);
    await act(async () => undefined);
    const grid = screen.getByRole("list", { name: "Tài liệu" });
    expect(grid.querySelectorAll("img")).toHaveLength(1);
    expect(grid.querySelectorAll("[data-cover=failed]")).toHaveLength(1);
    expect(grid.querySelectorAll("[data-cover=too_big]")).toHaveLength(1);
    fireEvent.change(screen.getByRole("searchbox", { name: "Tìm bài hoặc tác giả" }), { target: { value: "devlin" } });
    expect(docNames()).toEqual(["BERT: tiền huấn luyện"]);
  });

  it("Bỏ khỏi thư viện có toast Hoàn tác ghi lại đúng mục", async () => {
    const { controller, shown } = setup({ recents });
    await act(async () => undefined);
    fireEvent.click(screen.getAllByRole("button", { name: /Thao tác với Đường đi.pdf/ })[0]);
    await act(async () => undefined);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Bỏ khỏi thư viện" }));
    await act(async () => undefined);
    expect(controller.forgetRecent).toHaveBeenCalledWith("/a/Đường đi.pdf");
    const toast = last(shown);
    expect(toast.message).toBe("Đã bỏ “Đường đi.pdf” khỏi thư viện. File vẫn còn trên máy.");
    await act(async () => toast.data.action!.onClick({} as never));
    const added = invoke.mock.calls.find(([cmd]) => cmd === "add_recent");
    expect(added?.[1]).toEqual({ entry: expect.objectContaining({ pdf: "/a/Đường đi.pdf", status: "new" }) });
    expect((added![1] as { entry: object }).entry).not.toHaveProperty("pdf_exists");
    expect(controller.dispatch).toHaveBeenCalledWith({ type: "recents_loaded", recents: [] });
  });

  it("Dịch… mở hộp thoại Dịch, không dịch thẳng", async () => {
    const { controller, props } = setup({ recents });
    fireEvent.click(screen.getAllByRole("button", { name: /Thao tác với BERT/ })[0]);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Dịch…" }));
    expect(props.onTranslate).toHaveBeenCalledWith("/a/bert.pdf");
    expect(controller.translate).not.toHaveBeenCalled();
  });

  it("chọn nhiều bài rồi Dịch… mở hộp Dịch gộp với đúng các bài, không dịch thẳng; Bỏ chọn xóa lựa chọn", async () => {
    const { controller, props } = setup({ recents });
    expect(screen.queryByRole("region", { name: "Các bài đã chọn" })).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "Chọn BERT: tiền huấn luyện" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Chọn Đường đi.pdf" }));
    const bar = within(screen.getByRole("region", { name: "Các bài đã chọn" }));
    expect(bar.getByText("Đã chọn 2 bài")).toBeTruthy();
    fireEvent.click(bar.getByRole("button", { name: "Dịch…" }));
    expect(props.onTranslateMany).toHaveBeenCalledWith(["/a/bert.pdf", "/a/Đường đi.pdf"]);
    expect(controller.translate).not.toHaveBeenCalled();
    expect(controller.translateFiles).not.toHaveBeenCalled();
    fireEvent.click(bar.getByRole("button", { name: "Bỏ chọn" }));
    expect(screen.queryByRole("region", { name: "Các bài đã chọn" })).toBeNull();
  });
});

describe("hàng đợi trong Thư viện", () => {
  it("việc đang chạy: bước hiện tại, ba bước mở ra được (bước bỏ qua), tiền đã tốn so với ước tính", () => {
    setup({ queue: runningQueue(), recents: [recent("/a/bert.pdf", { title_vi: "BERT tiếng Việt" })] });
    const list = screen.getByRole("list", { name: "Hàng đợi dịch" });
    const [running, wait1, wait2] = within(list).getAllByRole("listitem");
    expect(running.textContent).toContain("BERT tiếng Việt");
    expect(running.textContent).toContain("Bước 3/3: Translate Paragraphs · còn khoảng 15 giây");
    expect(wait1.textContent).toContain("Thứ 1 trong hàng đợi");
    expect(wait2.textContent).toContain("Thứ 2 trong hàng đợi");
    fireEvent.click(within(running).getByRole("button", { name: "Xem chi tiết" }));
    expect(running.textContent).toContain("Đọc chữ (OCR) · bỏ qua");
    expect(running.textContent).toContain("Rút thuật ngữ");
    expect(running.textContent).toContain("Dịch và dựng PDF · 41%");
    expect(running.textContent).toContain("Đã tốn 0,0016 USD trên khoảng 0,002 USD");
  });

  it("Dừng phải bấm hai lần; lần đầu chỉ đổi nhãn trong 3 giây", () => {
    vi.useFakeTimers();
    const { controller } = setup({ queue: runningQueue() });
    const stop = () => screen.getByRole("button", { name: /Dừng dịch|Bấm lần nữa để dừng/ });
    fireEvent.click(stop());
    expect(stop().textContent).toBe("Bấm lần nữa để dừng");
    expect(controller.cancelJob).not.toHaveBeenCalled();
    act(() => void vi.advanceTimersByTime(STOP_ARM_MS));
    expect(stop().textContent).toBe("Dừng dịch");
    fireEvent.click(stop());
    fireEvent.click(stop());
    expect(controller.cancelJob).toHaveBeenCalledWith("run");
  });

  it("Đọc bản gốc mở bài đang dịch", () => {
    const { controller } = setup({ queue: runningQueue() });
    fireEvent.click(screen.getByRole("button", { name: "Đọc bản gốc" }));
    expect(controller.openPdf).toHaveBeenCalledWith("/a/bert.pdf");
  });

  it("Bỏ khỏi hàng đợi rồi Hoàn tác đặt lại đúng chỗ", async () => {
    const queue = runningQueue();
    const { controller, shown } = setup({ queue });
    fireEvent.click(screen.getAllByRole("button", { name: "Bỏ khỏi hàng đợi" })[1]);
    await act(async () => undefined);
    expect(controller.cancelJob).toHaveBeenCalledWith("wait2");
    expect(last(shown).message).toBe("Đã bỏ “cho2.pdf” khỏi hàng đợi.");
    await act(async () => last(shown).data.action!.onClick({} as never));
    expect(controller.restoreJob).toHaveBeenCalledWith({ job: queue.jobs[2], index: 2 });
    // in the real queue: restored to its exact previous position
    const removed = queueReducer(queue, { type: "cancel", id: "wait2" });
    const back = queueReducer(removed, { type: "restore", job: queue.jobs[2], index: 2 });
    expect(back.jobs.map((j) => j.id)).toEqual(["run", "wait", "wait2"]);
  });

  const failedQueue = (message: string) =>
    queueOf([
      { type: "add", id: "e", pdf: "/a/bert.pdf", outDir: "/a/bert-vi", options, estimate },
      { type: "starting", id: "e" },
      { type: "started", id: "e" },
      { type: "event", id: "e", event: { type: "stage", stage: "translate", message: "", cost_usd: 0.01 } },
      {
        type: "event",
        id: "e",
        event: { type: "progress", stage: "translate", percent: 55, current: null, total: null, message: "", cost_usd: 0.02 },
      },
      { type: "stderr", id: "e", line: "Traceback" },
      { type: "event", id: "e", event: { type: "error", message, log_path: "/a/bert-vi/run.log" } },
      { type: "exit", id: "e", code: 1, cancelled: false },
    ]);

  it("thẻ lỗi: nguyên nhân dễ hiểu, đã dịch X/Y trang, Mở Cài đặt, Xem nhật ký, Thử lại, ✕ có Hoàn tác", async () => {
    const queue = failedQueue("401 invalid api key");
    const { controller, props, shown } = setup({ queue });
    const card = within(screen.getByRole("list", { name: "Hàng đợi dịch" })).getByRole("listitem");
    expect(card.textContent).toContain("Key bị từ chối.");
    expect(card.textContent).toContain("Dừng ở bước 3/3 · đã dịch 1/2 trang · đã tốn 0,02 USD");
    fireEvent.click(within(card).getByRole("button", { name: "Mở Cài đặt" }));
    expect(props.onSettings).toHaveBeenCalled();
    fireEvent.click(within(card).getByRole("button", { name: "Xem nhật ký" }));
    expect(props.onShowLog).toHaveBeenCalledWith({ tail: ["Traceback"], logPath: "/a/bert-vi/run.log" });
    fireEvent.click(within(card).getByRole("button", { name: "Thử lại" }));
    expect(controller.retryJob).toHaveBeenCalledWith("e");
    fireEvent.click(within(card).getByRole("button", { name: "Bỏ thẻ lỗi của bert.pdf" }));
    expect(controller.removeJob).toHaveBeenCalledWith("e");
    await act(async () => last(shown).data.action!.onClick({} as never));
    expect(controller.restoreJob).toHaveBeenCalledWith({ job: queue.jobs[0], index: 0 });
    // in the real queue, a dismissed error card can be restored too
    const gone = queueReducer(queue, { type: "remove", id: "e" });
    expect(queueReducer(gone, { type: "restore", job: queue.jobs[0], index: 0 }).jobs.map((j) => j.id)).toEqual(["e"]);
  });

  it("Thử lại giữ lựa chọn đã chụp lúc xếp hàng dù Cài đặt đã đổi, không bỏ bộ nhớ đệm", () => {
    const queue = failedQueue("429 Too Many Requests");
    setup({ queue, settings: { ...initialState.settings, model: "openai/moi", noReview: false } });
    expect(screen.queryByRole("button", { name: "Mở Cài đặt" })).toBeNull();
    const again = queueReducer(queue, { type: "retry", id: "e2", job: queue.jobs[0] });
    expect(again.jobs).toHaveLength(1);
    expect(again.jobs[0]).toMatchObject({
      id: "e2",
      phase: "waiting",
      kind: "translate",
      options: { model: "openai/cu", noReview: true, ignoreCache: false },
      estimate,
    });
  });
});

describe("việc dừng vì hết lượt hoặc hết tiền", () => {
  const stopped = (code: string, model = "claude/a") =>
    queueOf([
      { type: "add", id: "e", pdf: "/a/bert.pdf", outDir: "/a/bert-vi", options: { ...options, model }, estimate },
      { type: "starting", id: "e" },
      { type: "started", id: "e" },
      { type: "event", id: "e", event: { type: "stage", stage: "translate", message: "", cost_usd: null } },
      { type: "event", id: "e", event: { type: "error", message: "bị từ chối", log_path: null, code } },
      { type: "exit", id: "e", code: 1, cancelled: false },
    ]);
  const card = () => within(screen.getByRole("list", { name: "Hàng đợi dịch" })).getByRole("listitem");
  const at = (model: string) => ({ settings: { ...initialState.settings, model } });

  it("gói Claude hết lượt: Quản lý mức dùng mở trang của Claude, Dịch tiếp giữ model cũ; không nhắc tới tiền hay key", () => {
    const { controller, props } = setup({ queue: stopped("plan_limit"), ...at("claude/a") });
    expect(card().textContent).toContain("Gói Claude đã hết lượt.");
    expect(card().textContent).toContain("dùng gói Claude");
    expect(card().textContent).not.toMatch(/USD|chưa biết giá|key/);
    fireEvent.click(within(card()).getByRole("button", { name: "Quản lý mức dùng" }));
    expect(openUrl).toHaveBeenCalledWith("https://claude.ai/new#settings/usage");
    fireEvent.click(within(card()).getByRole("button", { name: "Dịch tiếp" }));
    expect(controller.retryJob).toHaveBeenLastCalledWith("e");
    expect(within(card()).queryByRole("button", { name: /Dịch tiếp bằng/ })).toBeNull(); // Settings still names the same model
    fireEvent.click(within(card()).getByRole("button", { name: "Đổi model…" }));
    expect(props.onSettings).toHaveBeenCalled();
  });

  it("gói ChatGPT hết lượt: Quản lý mức dùng mở trang của ChatGPT, vẫn dịch tiếp hay đổi model được", () => {
    setup({ queue: stopped("plan_limit", "chatgpt/a"), ...at("chatgpt/a") });
    expect(card().textContent).toContain("Gói ChatGPT đã hết lượt.");
    expect(card().textContent).not.toMatch(/USD|key/);
    fireEvent.click(within(card()).getByRole("button", { name: "Quản lý mức dùng" }));
    expect(openUrl).toHaveBeenLastCalledWith("https://chatgpt.com/settings/usage");
    expect(within(card()).getByRole("button", { name: "Dịch tiếp" })).toBeTruthy();
    expect(within(card()).getByRole("button", { name: "Đổi model…" })).toBeTruthy();
  });

  it("đã đổi model trong Cài đặt: dịch tiếp bằng model mới, thẻ ghi các model đã dùng", () => {
    const queue = stopped("plan_limit");
    const { controller } = setup({ queue, ...at("openrouter/b") });
    fireEvent.click(within(card()).getByRole("button", { name: "Dịch tiếp bằng openrouter/b" }));
    expect(controller.retryJob).toHaveBeenLastCalledWith("e", "openrouter/b");
    cleanup();
    const again = queueReducer(queue, { type: "retry", id: "e2", job: queue.jobs[0], model: "openrouter/b" });
    const failed = [
      { type: "starting", id: "e2" },
      { type: "event", id: "e2", event: { type: "error", message: "hết tiền", log_path: null, code: "billing" } },
      { type: "exit", id: "e2", code: 1, cancelled: false },
    ].reduce((q, a) => queueReducer(q, a as Parameters<typeof queueReducer>[1]), again);
    setup({ queue: failed, ...at("openrouter/b") });
    expect(card().textContent).toContain("Tài khoản hết tiền.");
    expect(card().textContent).toContain("Model đã dùng: claude/a, openrouter/b");
    expect(within(card()).queryByRole("button", { name: "Quản lý mức dùng" })).toBeNull();
  });

  it.each(["auth", "network", "rate_limit"])("%s: Dịch tiếp, hoặc dịch tiếp bằng model vừa chọn trong Cài đặt", (code) => {
    setup({ queue: stopped(code, "openai/a"), ...at("openrouter/b") });
    expect(within(card()).getByRole("button", { name: "Dịch tiếp" })).toBeTruthy();
    expect(within(card()).getByRole("button", { name: "Dịch tiếp bằng openrouter/b" })).toBeTruthy();
    expect(within(card()).queryByRole("button", { name: "Quản lý mức dùng" })).toBeNull();
  });

  it("cổng model không chạy được: đổi model không giúp gì nên không mời", () => {
    setup({ queue: stopped("gateway", "openai/a"), ...at("openrouter/b") });
    expect(within(card()).getByRole("button", { name: "Dịch tiếp" })).toBeTruthy();
    expect(within(card()).queryByRole("button", { name: /Dịch tiếp bằng/ })).toBeNull();
  });
});

describe("toast khi việc kết thúc", () => {
  function Host({ controller, toasts }: { controller: Controller; toasts: ReturnType<typeof fakeToasts>["toasts"] }) {
    useJobToasts(controller, toasts);
    return null;
  }

  it("xong: toast Đã dịch xong · X USD có nút Mở, việc rời hàng đợi; lỗi của bài khác: toast lỗi không tự tắt", () => {
    let q = runningQueue();
    const lines = fresh
      .trim()
      .split("\n")
      .map((l) => JSON.parse(l) as { t: number; event: TranslateEvent });
    q = queueReducer(q, { type: "event", id: "run", event: last(lines).event });
    q = queueReducer(q, { type: "exit", id: "run", code: 0, cancelled: false });
    const controller = fakeController({ queue: q, recents: [recent("/a/bert.pdf", { title_vi: "BERT tiếng Việt" })] });
    const { toasts, shown } = fakeToasts();
    const { rerender } = render(<Host controller={controller} toasts={toasts} />);
    expect(shown).toHaveLength(1);
    expect(shown[0].message).toBe("Đã dịch xong · 0,0016 USD");
    expect(shown[0].data.description).toBe("BERT tiếng Việt");
    shown[0].data.action!.onClick({} as never);
    expect(controller.openPdf).toHaveBeenCalledWith("/a/bert.pdf");
    expect(controller.removeJob).toHaveBeenCalledWith("run");
    rerender(<Host controller={{ ...controller }} toasts={toasts} />);
    expect(shown).toHaveLength(1);

    const failed = fakeController({
      queue: queueOf([
        { type: "add", id: "x", pdf: "/a/khac.pdf", outDir: "/a/khac-vi", options },
        { type: "starting", id: "x" },
        { type: "start_failed", id: "x", message: "thiếu key cho model m" },
      ]),
    });
    render(<Host controller={failed} toasts={toasts} />);
    expect(last(shown)).toMatchObject({ message: "Dịch “khac.pdf” không thành công", error: true });
    expect(last(shown).data.duration).toBe(Number.POSITIVE_INFINITY);
    expect(failed.removeJob).not.toHaveBeenCalled();
  });
});
