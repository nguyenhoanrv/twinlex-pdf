// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { SplitView, toggleSolo } from "./split-view";

// happy-dom does no layout: give the panel group a 1000px width so react-resizable-panels can compute the layout.
const realRect = HTMLElement.prototype.getBoundingClientRect;
const realWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetWidth");
beforeAll(() => {
  HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    const w = this.hasAttribute("data-group") ? 1000 : this.getAttribute("role") === "separator" ? 4 : 498;
    return { x: 0, y: 0, left: 0, top: 0, right: w, bottom: 500, width: w, height: 500, toJSON: () => ({}) } as DOMRect;
  };
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: () => 1000 });
});
afterAll(() => {
  HTMLElement.prototype.getBoundingClientRect = realRect;
  if (realWidth) Object.defineProperty(HTMLElement.prototype, "offsetWidth", realWidth);
});
afterEach(cleanup);

const view = (props: Partial<React.ComponentProps<typeof SplitView>> = {}) =>
  render(<SplitView left={<div>gốc</div>} right={<div>dịch</div>} narrow={false} pane="dst" onSwipe={() => undefined} {...props} />);

const separator = () => screen.getByRole("separator", { name: "Chia khung bản gốc và bản dịch" });
const press = async (key: string, expected: number) => {
  act(() => void fireEvent.keyDown(separator(), { key }));
  await waitFor(() => expect(separator().getAttribute("aria-valuenow")).toBe(String(expected)));
  expect(separator().getAttribute("aria-valuetext")).toBe(`Bản gốc ${expected}%`);
};

describe("vạch chia hai khung", () => {
  it("mặc định chia đều; mũi tên đổi 5%, Home và End tới biên 25–75, Enter về 50%", async () => {
    view();
    expect(separator().getAttribute("aria-valuenow")).toBe("50");
    await press("ArrowRight", 55);
    await press("ArrowRight", 60);
    await press("Enter", 50);
    await press("ArrowLeft", 45);
    await press("Home", 25);
    await press("ArrowLeft", 25);
    await press("End", 75);
    await press("ArrowRight", 75);
  });

  it("bấm đúp về 50%", async () => {
    view();
    await press("End", 75);
    act(() => void fireEvent.doubleClick(separator()));
    await waitFor(() => expect(separator().getAttribute("aria-valuenow")).toBe("50"));
  });

  it("một khung: vuốt hai ngón trên trackpad chuyển khung, vuốt dọc thì không", () => {
    const onSwipe = vi.fn();
    const { container } = view({ narrow: true, pane: "src", onSwipe });
    const root = container.firstElementChild!;
    expect(root.getAttribute("data-pane")).toBe("src");
    act(() => void root.dispatchEvent(new WheelEvent("wheel", { deltaX: 0, deltaY: 200, bubbles: true, cancelable: true })));
    expect(onSwipe).not.toHaveBeenCalled();
    act(() => void root.dispatchEvent(new WheelEvent("wheel", { deltaX: 120, deltaY: 0, bubbles: true, cancelable: true })));
    expect(onSwipe).toHaveBeenCalledWith("next");
  });

  it("một khung: vuốt bằng ngón tay sang phải để về bản gốc", () => {
    const onSwipe = vi.fn();
    const { container } = view({ narrow: true, pane: "dst", onSwipe });
    const root = container.firstElementChild!;
    root.dispatchEvent(new PointerEvent("pointerdown", { pointerId: 1, pointerType: "touch", clientX: 100, clientY: 200, bubbles: true }));
    root.dispatchEvent(new PointerEvent("pointerup", { pointerId: 1, pointerType: "touch", clientX: 220, clientY: 210, bubbles: true }));
    expect(onSwipe).toHaveBeenCalledWith("prev");
  });

  it("xem riêng một bên rồi về hai khung: đúng tỉ lệ đã kéo, vạch chia trở lại", async () => {
    const { container, rerender } = view();
    const root = container.firstElementChild!;
    await press("End", 75);
    for (const solo of ["src", "dst"] as const) {
      rerender(<SplitView left={<div>gốc</div>} right={<div>dịch</div>} narrow={false} pane="src" solo={solo} onSwipe={() => undefined} />);
      expect(root.hasAttribute("data-single")).toBe(true);
      expect(root.getAttribute("data-pane")).toBe(solo);
    }
    rerender(<SplitView left={<div>gốc</div>} right={<div>dịch</div>} narrow={false} pane="src" solo={null} onSwipe={() => undefined} />);
    expect(root.hasAttribute("data-single")).toBe(false);
    expect(root.hasAttribute("data-pane")).toBe(false);
    expect(separator().getAttribute("aria-valuenow")).toBe("75");
    expect(separator().getAttribute("aria-valuetext")).toBe("Bản gốc 75%");
  });

  it("xem riêng không bắt vuốt; cửa sổ hẹp theo khung đang chọn", () => {
    const onSwipe = vi.fn();
    const { container, rerender } = view({ solo: "dst", onSwipe });
    const root = container.firstElementChild!;
    root.dispatchEvent(new WheelEvent("wheel", { deltaX: 300, bubbles: true, cancelable: true }));
    expect(onSwipe).not.toHaveBeenCalled();
    rerender(<SplitView left={<div>gốc</div>} right={<div>dịch</div>} narrow pane="src" solo="dst" onSwipe={onSwipe} />);
    expect(root.getAttribute("data-pane")).toBe("src");
  });

  it("cửa sổ rộng không bắt vuốt", () => {
    const onSwipe = vi.fn();
    const { container } = view({ onSwipe });
    container.firstElementChild!.dispatchEvent(new WheelEvent("wheel", { deltaX: 300, bubbles: true, cancelable: true }));
    expect(onSwipe).not.toHaveBeenCalled();
  });
});

describe("xem riêng một bên", () => {
  it("bấm cùng bên thì về hai khung, bên kia thì chuyển", () => {
    expect(toggleSolo(null, "src")).toBe("src");
    expect(toggleSolo("src", "src")).toBeNull();
    expect(toggleSolo("src", "dst")).toBe("dst");
  });

});
