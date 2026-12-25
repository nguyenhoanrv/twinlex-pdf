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
  const onSolo = vi.fn();
  const view = render(
    <StateContext.Provider value={state}>
      <DispatchContext.Provider value={vi.fn()}>
        <Panes
          onReader={vi.fn()}
          narrow={narrow}
          pane="dst"
          onPane={vi.fn()}
          solo={solo}
          onSolo={onSolo}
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
  return { onSolo, root, section };
}

describe("xem riêng một bên ở đầu khung", () => {
  it("chưa có bản dịch: chỉ xem bản dịch vẫn hiện trạng thái chưa có bản dịch, khung gốc bị ẩn và không nhận focus", async () => {
    const { onSolo } = await show(untranslated);
    fireEvent.click(screen.getByRole("button", { name: "Chỉ xem bản dịch" }));
    expect(onSolo).toHaveBeenLastCalledWith("dst");
    fireEvent.click(screen.getByRole("button", { name: "Chỉ xem bản gốc" }));
    expect(onSolo).toHaveBeenLastCalledWith("src");
    cleanup();

    const solo = await show(untranslated, { solo: "dst" });
    expect(solo.root.getAttribute("data-pane")).toBe("dst");
    expect(screen.getByText("Chưa có bản dịch")).toBeTruthy();
    expect(solo.section("Bản gốc").hasAttribute("inert")).toBe(true);
    expect(solo.section("Bản dịch").hasAttribute("inert")).toBe(false);
    const back = screen.getByRole("button", { name: "Về hai khung" });
    expect(back.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(back);
    expect(solo.onSolo).toHaveBeenLastCalledWith(null);
  });

  it("có bản dịch, chỉ xem bản gốc: khung bản dịch bị ẩn, bấm Chỉ xem bản dịch thì chuyển thẳng", async () => {
    const { root, section, onSolo } = await show(translated, { solo: "src" });
    expect(root.getAttribute("data-pane")).toBe("src");
    expect(section("Bản dịch").hasAttribute("inert")).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Chỉ xem bản dịch" }));
    expect(onSolo).toHaveBeenLastCalledWith("dst");
  });

  it("cửa sổ hẹp: không có nút, khung hiện theo khung đang chọn", async () => {
    const { root } = await show(translated, { narrow: true, solo: "src" });
    expect(root.getAttribute("data-pane")).toBe("dst");
    expect(screen.queryByRole("button", { name: /Chỉ xem|Về hai khung/ })).toBeNull();
  });
});
