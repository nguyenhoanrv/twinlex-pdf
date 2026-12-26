// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type AppState, DispatchContext, initialState, StateContext } from "../state/store";
import type { TranslateResult } from "../translate/client";
import type { Solo } from "./split-view";

vi.mock("../state/toasts", () => ({
  toasts: { show: vi.fn(), error: vi.fn(), deleted: vi.fn(), closeScope: vi.fn(), setDocument: vi.fn() },
}));
vi.mock("@tauri-apps/plugin-fs", () => ({ readFile: vi.fn(async () => new Uint8Array([1, 2, 3])) }));

/** Fake Reader: records opens; the left pane has a page count and a current page. */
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
const { ViewMode } = await import("./view-mode");

afterEach(cleanup);

const result = {
  status: "ok",
  input: "/d/a.pdf",
  out_dir: "/d/a-vi",
  outputs: [],
  finished_at: "2026-11-20T10:00:00Z",
  run_id: "r1",
  run_ids: ["r1"],
  title: null,
  title_vi: null,
} as TranslateResult;
const translated: AppState = {
  ...initialState,
  doc: { path: "/d/a.pdf" },
  translation: { mono: "/d/a-vi/a.mono.pdf", result, date: result.finished_at },
};
const untranslated: AppState = { ...initialState, doc: { path: "/d/a.pdf" } };

async function show(state: AppState, { solo = null, narrow = false }: { solo?: Solo; narrow?: boolean } = {}) {
  const view = render(
    <StateContext.Provider value={state}>
      <DispatchContext.Provider value={vi.fn()}>
        <Panes
          onReader={vi.fn()}
          narrow={narrow}
          pane="dst"
          onPane={vi.fn()}
          solo={solo}
          onSolo={vi.fn()}
          onReportPage={vi.fn()}
          onTranslate={vi.fn()}
          onRetry={vi.fn()}
          onOpenSettings={vi.fn()}
          onShowLog={vi.fn()}
        />
      </DispatchContext.Provider>
    </StateContext.Provider>,
  );
  await act(async () => undefined);
  const root = view.container.firstElementChild!;
  const section = (name: string) => screen.getByRole("region", { name });
  return { root, section };
}

describe("xem riêng một bên", () => {
  it("chưa có bản dịch: chỉ xem bản dịch vẫn hiện trạng thái chưa có bản dịch, khung gốc bị ẩn và không nhận focus", async () => {
    const solo = await show(untranslated, { solo: "dst" });
    expect(solo.root.getAttribute("data-pane")).toBe("dst");
    expect(screen.getByText("Chưa có bản dịch")).toBeTruthy();
    expect(solo.section("Bản gốc").hasAttribute("inert")).toBe(true);
    expect(solo.section("Bản dịch").hasAttribute("inert")).toBe(false);
  });

  it("có bản dịch, chỉ xem bản gốc: khung bản dịch bị ẩn", async () => {
    const { root, section } = await show(translated, { solo: "src" });
    expect(root.getAttribute("data-pane")).toBe("src");
    expect(section("Bản dịch").hasAttribute("inert")).toBe(true);
  });

  it("cửa sổ hẹp: khung hiện theo khung đang chọn", async () => {
    const { root } = await show(translated, { narrow: true, solo: "src" });
    expect(root.getAttribute("data-pane")).toBe("dst");
  });

  it("nút Cách xem trên thanh đọc: chọn một bên, về song song; cửa sổ hẹp không có Song song", () => {
    const onSolo = vi.fn();
    const onPane = vi.fn();
    const view = render(<ViewMode narrow={false} pane="src" onPane={onPane} solo={null} onSolo={onSolo} />);
    fireEvent.click(screen.getByRole("button", { name: "Dịch" }));
    expect(onSolo).toHaveBeenLastCalledWith("dst");
    view.rerender(<ViewMode narrow={false} pane="src" onPane={onPane} solo="dst" onSolo={onSolo} />);
    fireEvent.click(screen.getByRole("button", { name: "Song song" }));
    expect(onSolo).toHaveBeenLastCalledWith(null);
    view.rerender(<ViewMode narrow pane="src" onPane={onPane} solo={null} onSolo={onSolo} />);
    expect(screen.queryByRole("button", { name: "Song song" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Dịch" }));
    expect(onPane).toHaveBeenLastCalledWith("dst");
  });
});
