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
import { type AppState, initialState } from "../state/store";
import { createToasts, type ToastData } from "../state/toasts";
import type { RecentView } from "../translate/client";
import type { Cover, CoverLoader } from "./doc-cover";
import { LibraryScreen } from "./library-screen";

class SeenAtOnce {
  constructor(private readonly cb: (entries: { isIntersecting: boolean }[]) => void) {}
  observe() {
    this.cb([{ isIntersecting: true }]);
  }
  disconnect() {}
}
beforeEach(() => vi.stubGlobal("IntersectionObserver", SeenAtOnce));

afterEach(() => {
  cleanup();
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
  const props = { onTranslate: vi.fn(), onTranslateMany: vi.fn() };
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
