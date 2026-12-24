// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Overlay } from "../../pdf/overlay";
import type { SyncScroll } from "../../pdf/sync-scroll";
import type { PdfPane } from "../../pdf/viewer";
import { type SelectionActions, SelectionBar } from "./selection-bar";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const anchor = { top: 300, bottom: 320, left: 100, right: 300 };
const actions = (over: Partial<SelectionActions> = {}): SelectionActions => ({
  highlightBlocked: null,
  lastColor: "yellow",
  onHighlight: vi.fn(),
  onNote: vi.fn(),
  onExplain: vi.fn(),
  onAsk: vi.fn(),
  ...over,
});

/** Minimal fake PDF.js container: just enough for `Overlay` to register its listeners. */
function fakePane(): PdfPane {
  const container = document.createElement("div");
  document.body.append(container);
  return {
    container,
    doc: {},
    viewer: { getPageView: () => undefined, pagesCount: 0, currentPageNumber: 1 },
    eventBus: { on: () => undefined },
  } as unknown as PdfPane;
}

describe("SelectionBar khi bôi chọn", () => {
  it("bốn ô màu có nhãn ý nghĩa, Ghi chú, Giải thích, Hỏi; mọi nút có tooltip; ô màu gọi đúng màu", () => {
    const on = actions({ lastColor: "red" });
    render(<SelectionBar anchor={anchor} selection={on} />);
    const bar = screen.getByRole("toolbar", { name: "Thao tác với đoạn đã chọn" });
    expect(bar.closest(".pt-ui")).not.toBeNull();
    const swatches = within(screen.getByRole("group", { name: "Highlight theo màu" })).getAllByRole("button");
    expect(swatches.map((b) => b.getAttribute("aria-label"))).toEqual([
      "Highlight vàng: Ý chính",
      "Highlight xanh dương: Cần xem lại",
      "Highlight đỏ: Dịch sai",
      "Highlight xanh lá: Ghi nhớ",
    ]);
    // the most recent colour is marked and labelled with the H key
    const red = screen.getByRole("button", { name: "Highlight đỏ: Dịch sai" });
    expect(red.dataset.last).toBe("true");
    expect(red.title).toBe("Dịch sai (H)");
    fireEvent.click(screen.getByRole("button", { name: "Highlight xanh lá: Ghi nhớ" }));
    expect(on.onHighlight).toHaveBeenCalledWith("green");
    fireEvent.click(screen.getByRole("button", { name: "Giải thích" }));
    fireEvent.click(screen.getByRole("button", { name: "Hỏi" }));
    expect(on.onExplain).toHaveBeenCalledTimes(1);
    expect(on.onAsk).toHaveBeenCalledTimes(1);
    for (const b of within(bar).getAllByRole("button")) expect(b.getAttribute("title")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Sửa bản dịch" })).toBeNull();
  });

  it("highlight bị khóa: ô màu và Ghi chú khóa, tooltip nêu lý do", () => {
    const on = actions({ highlightBlocked: "Highlight dùng ở chế độ hai khung" });
    render(<SelectionBar anchor={anchor} selection={on} />);
    for (const name of ["Highlight vàng: Ý chính", "Ghi chú"]) {
      const b = screen.getByRole("button", { name }) as HTMLButtonElement;
      expect(b.disabled).toBe(true);
      expect(b.title).toContain("hai khung");
    }
    expect((screen.getByRole("button", { name: "Giải thích" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("nút Ghi chú gọi onNote, không highlight", () => {
    const on = actions();
    render(<SelectionBar anchor={anchor} selection={on} />);
    fireEvent.click(screen.getByRole("button", { name: "Ghi chú" }));
    expect(on.onNote).toHaveBeenCalledTimes(1);
    expect(on.onHighlight).not.toHaveBeenCalled();
  });

  it("Sửa bản dịch chỉ có khi được cấp (bên bản dịch); bị khóa thì nêu lý do và không gọi", () => {
    const onEdit = vi.fn();
    const { rerender } = render(<SelectionBar anchor={anchor} selection={actions()} edit={{ blocked: null, onEdit }} />);
    fireEvent.click(screen.getByRole("button", { name: "Sửa bản dịch" }));
    expect(onEdit).toHaveBeenCalledTimes(1);
    rerender(<SelectionBar anchor={anchor} selection={actions()} edit={{ blocked: "Vùng chọn vắt qua nhiều đoạn", onEdit }} />);
    const b = screen.getByRole("button", { name: "Sửa bản dịch" }) as HTMLButtonElement;
    expect(b.disabled).toBe(true);
    expect(b.title).toBe("Vùng chọn vắt qua nhiều đoạn");
  });

  it("giữ vùng chọn của trang khi bấm (mousedown bị hủy)", () => {
    render(<SelectionBar anchor={anchor} selection={actions()} />);
    const ev = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    screen.getByRole("button", { name: "Highlight vàng: Ý chính" }).dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
  });

  it("bấm ô Highlight không phát lại onSelect (thả chuột trên thanh không bị coi là chọn chữ mới)", async () => {
    render(<SelectionBar anchor={anchor} selection={actions()} />);
    const overlay = new Overlay({ src: fakePane(), dst: fakePane() }, { scrollPane: () => undefined } as unknown as SyncScroll);
    const read = vi.spyOn(overlay, "readSelection");
    const onSelect = vi.fn();
    overlay.onSelect(onSelect);
    const swatch = screen.getByRole("button", { name: "Highlight vàng: Ý chính" });
    swatch.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, button: 0 }));
    await act(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });
    // control case: a mouseup on a regular element is read
    const plain = document.createElement("div");
    document.body.append(plain);
    expect(read).not.toHaveBeenCalled();
    plain.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, button: 0 }));
    await act(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });
    overlay.destroy();
    expect(read).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledTimes(1);
  });
});
