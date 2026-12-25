// @vitest-environment happy-dom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type AppState, DispatchContext, initialState, StateContext } from "../state/store";
import type { RecentView } from "../translate/client";
import { resumeMessage, resumePageOf } from "./resume-reading";

const toastShow = vi.fn((_message: string, _options?: { action?: { label: string; onClick(): void } }) => 1);
vi.mock("../state/toasts", () => ({
  toasts: {
    show: (m: string, o?: { action?: { label: string; onClick(): void } }) => toastShow(m, o),
    error: vi.fn(),
    deleted: vi.fn(),
    closeScope: vi.fn(),
    setDocument: vi.fn(),
  },
}));
vi.mock("@tauri-apps/plugin-fs", () => ({ readFile: vi.fn(async () => new Uint8Array([1, 2, 3])) }));

/** Fake Reader: records opens; the left pane has a page count and a current page. */
const readers: FakeReader[] = [];
class FakeReader {
  openLeftCalls: (number | null | undefined)[] = [];
  goToPage = vi.fn((page: number) => {
    this.left.viewer.currentPageNumber = page;
    this.listeners.forEach((fn) => fn());
  });
  listeners = new Set<() => void>();
  left = { doc: null as object | null, viewer: { currentPageNumber: 1, pagesCount: 20 } };
  right = { doc: null };
  overlay = { onJump: () => () => undefined };
  sync = { align: vi.fn() };
  constructor() {
    readers.push(this);
  }
  openLeft = vi.fn(async (_bytes: Uint8Array | null, page?: number | null) => {
    this.openLeftCalls.push(page);
    this.left.doc = {};
    this.left.viewer.currentPageNumber = page && page <= this.left.viewer.pagesCount ? page : 1;
    this.listeners.forEach((fn) => fn());
  });
  openRight = vi.fn(async () => undefined);
  isNewVersion = () => false;
  relayout = vi.fn(async () => undefined);
  destroy = vi.fn();
  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };
  getSnapshot = () => ({ page: this.left.doc ? this.left.viewer.currentPageNumber : 0, pages: 20, scale: 1, syncOn: true, docs: 1 });
}
vi.mock("../pdf/reader", () => ({ Reader: FakeReader }));

const { Panes } = await import("./panes");

const recent = (pdf: string, last_page: number | null): RecentView =>
  ({
    pdf,
    out_dir: "/d/a-vi",
    date: "2026-11-20T10:00:00+07:00",
    total_pages: 20,
    model: null,
    pages: null,
    status: "new",
    opened_at: "2026-11-20T10:00:00+07:00",
    last_page,
    last_read_at: null,
    title: null,
    title_vi: null,
  }) as RecentView;

function show(state: AppState) {
  const onReportPage = vi.fn();
  const view = render(
    <StateContext.Provider value={state}>
      <DispatchContext.Provider value={vi.fn()}>
        <Panes
          onReader={vi.fn()}
          narrow={false}
          pane="src"
          onPane={vi.fn()}
          solo={null}
          onSolo={vi.fn()}
          onReportPage={onReportPage}
          onTranslate={vi.fn()}
          onRetry={vi.fn()}
          onOpenSettings={vi.fn()}
          onShowLog={vi.fn()}
        />
      </DispatchContext.Provider>
    </StateContext.Provider>,
  );
  return { onReportPage, view };
}

beforeEach(() => {
  readers.length = 0;
  toastShow.mockClear();
});
afterEach(cleanup);

describe("resumePageOf", () => {
  it("chỉ có trang 2 trở đi mới cần đọc tiếp", () => {
    const list = [recent("/d/a.pdf", 7), recent("/d/b.pdf", 1), recent("/d/c.pdf", null)];
    expect(resumePageOf(list, "/d/a.pdf")).toBe(7);
    expect(resumePageOf(list, "/d/b.pdf")).toBeNull();
    expect(resumePageOf(list, "/d/c.pdf")).toBeNull();
    expect(resumePageOf(list, "/d/x.pdf")).toBeNull();
  });
});

describe("mở bài có last_page", () => {
  it("mở thẳng ở trang đó, hiện toast có Về trang đầu, rồi mới ghi trang đang đọc", async () => {
    const { onReportPage } = show({ ...initialState, doc: { path: "/d/a.pdf" }, recents: [recent("/d/a.pdf", 7)] });
    await act(async () => undefined);
    const r = readers[0];
    expect(r.openLeftCalls).toEqual([7]);
    expect(toastShow).toHaveBeenCalledTimes(1);
    const [message, options] = toastShow.mock.calls[0];
    expect(message).toBe(resumeMessage(7));
    expect(message).toBe("Tiếp tục ở trang 7, chỗ bạn đọc lần trước");
    expect(options?.action?.label).toBe("Về trang đầu");
    expect(onReportPage.mock.calls).toEqual([[7]]); // page 1 right after loading does not overwrite the remembered position
    act(() => options?.action?.onClick());
    expect(r.goToPage).toHaveBeenCalledWith(1);
    expect(onReportPage).toHaveBeenLastCalledWith(1);
  });

  it("không có last_page thì mở ở đầu, không có toast", async () => {
    show({ ...initialState, doc: { path: "/d/a.pdf" }, recents: [recent("/d/a.pdf", null)] });
    await act(async () => undefined);
    expect(readers[0].openLeftCalls).toEqual([null]);
    expect(toastShow).not.toHaveBeenCalled();
  });

  it("trang nhớ vượt số trang (file đã đổi) thì mở ở đầu và không báo", async () => {
    show({ ...initialState, doc: { path: "/d/a.pdf" }, recents: [recent("/d/a.pdf", 99)] });
    await act(async () => undefined);
    expect(readers[0].left.viewer.currentPageNumber).toBe(1);
    expect(toastShow).not.toHaveBeenCalled();
  });
});
