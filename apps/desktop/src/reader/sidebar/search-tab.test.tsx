// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Reader } from "../../pdf/reader";
import type { SearchSnapshot } from "../../pdf/search";
import { SearchTab } from "./search-tab";
import { translationOf, withState } from "./test-utils";

afterEach(cleanup);

/** Fake reader with only the search part: the snapshot is set by the test, the commands are spies. */
function fakeSearchReader() {
  let snap: SearchSnapshot = { query: "", pane: "right", current: 0, total: 0, status: "idle", results: [], active: -1 };
  const listeners = new Set<() => void>();
  const search = {
    subscribe: (fn: () => void) => (listeners.add(fn), () => listeners.delete(fn)),
    getSnapshot: () => snap,
    find: vi.fn(),
    next: vi.fn(),
    prev: vi.fn(),
    select: vi.fn(),
    clear: vi.fn(),
    setPane: vi.fn(),
  };
  const set = (patch: Partial<SearchSnapshot>) =>
    act(() => {
      snap = { ...snap, ...patch };
      listeners.forEach((fn) => fn());
    });
  return { reader: { search } as unknown as Reader, search, set };
}

const result = (page: number, index: number, match = "attention") => ({ page, index, before: "self-", match, after: " layer" });

describe("tab Tìm", () => {
  it("Enter tìm, Enter lần nữa sang kết quả sau, Shift+Enter kết quả trước; nút trước/sau", async () => {
    const { reader, search, set } = fakeSearchReader();
    render(withState(<SearchTab reader={reader} />, { translation: translationOf() }));
    const input = screen.getByRole("searchbox", { name: "Từ cần tìm" });
    fireEvent.change(input, { target: { value: "attention" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(search.find).toHaveBeenCalledWith("attention", "right");
    await set({
      query: "attention",
      pane: "right",
      status: "found",
      total: 2,
      current: 1,
      results: [result(1, 0), result(3, 0)],
      active: 0,
    });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(search.next).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
    expect(search.prev).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Kết quả sau" }));
    fireEvent.click(screen.getByRole("button", { name: "Kết quả trước" }));
    expect(search.next).toHaveBeenCalledTimes(2);
    expect(search.prev).toHaveBeenCalledTimes(2);
    // Enter during composition (Telex) belongs to the input method
    fireEvent.keyDown(input, { key: "Enter", isComposing: true });
    expect(search.next).toHaveBeenCalledTimes(2);
  });

  it("danh sách kết quả nhóm theo trang, có trích đoạn, chỗ đang xem; bấm để tới", async () => {
    const { reader, search, set } = fakeSearchReader();
    render(withState(<SearchTab reader={reader} />, { translation: translationOf() }));
    fireEvent.change(screen.getByRole("searchbox", { name: "Từ cần tìm" }), { target: { value: "attention" } });
    await set({
      query: "attention",
      pane: "right",
      status: "found",
      total: 3,
      current: 2,
      results: [result(1, 0), result(3, 0), result(3, 1)],
      active: 1,
    });
    expect(screen.getByRole("status").textContent).toBe("3 kết quả · đang xem 2");
    const list = screen.getByRole("list", { name: "Kết quả tìm kiếm" });
    expect(within(list).getByText("Trang 1")).toBeTruthy();
    expect(within(list).getByText("Trang 3")).toBeTruthy();
    const items = within(list).getAllByRole("button");
    expect(items).toHaveLength(3);
    expect(items[1].getAttribute("aria-current")).toBe("true");
    expect(items[2].textContent).toBe("self-attention layer");
    expect(within(items[2]).getByText("attention").tagName).toBe("MARK");
    fireEvent.click(items[2]);
    expect(search.select).toHaveBeenCalledWith(2);
  });

  it("không thấy thì gợi ý tìm ở bản còn lại; toggle đổi khung tìm", async () => {
    const { reader, search, set } = fakeSearchReader();
    render(withState(<SearchTab reader={reader} />, { translation: translationOf() }));
    fireEvent.change(screen.getByRole("searchbox", { name: "Từ cần tìm" }), { target: { value: "xyz" } });
    await set({ query: "xyz", pane: "right", status: "empty" });
    expect(screen.getByRole("status").textContent).toContain("Không thấy “xyz” trong bản dịch");
    fireEvent.click(screen.getByRole("button", { name: "Thử tìm trong bản gốc" }));
    expect(search.find).toHaveBeenCalledWith("xyz", "left");
    fireEvent.click(screen.getByRole("button", { name: "Bản gốc" }));
    expect(search.find).toHaveBeenCalledTimes(2);
  });

  it("chưa có bản dịch: chỉ tìm trong bản gốc, không có toggle", () => {
    const { reader, search } = fakeSearchReader();
    render(withState(<SearchTab reader={reader} />));
    expect(screen.queryByRole("group", { name: "Tìm trong" })).toBeNull();
    const input = screen.getByRole("searchbox", { name: "Từ cần tìm" });
    fireEvent.change(input, { target: { value: "BERT" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(search.find).toHaveBeenCalledWith("BERT", "left");
  });

  it("⌘F (searchFocus đổi) đưa con trỏ vào ô tìm", () => {
    const { reader } = fakeSearchReader();
    const { rerender } = render(withState(<SearchTab reader={reader} />, { searchFocus: 0 }));
    (document.activeElement as HTMLElement | null)?.blur();
    rerender(withState(<SearchTab reader={reader} />, { searchFocus: 1 }));
    expect(document.activeElement).toBe(screen.getByRole("searchbox", { name: "Từ cần tìm" }));
  });
});
