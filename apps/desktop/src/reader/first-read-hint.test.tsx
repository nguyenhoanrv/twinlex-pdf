// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ParagraphMap } from "../pdf/parmap";
import type { Reader } from "../pdf/reader";
import { FirstReadHint, HINT_KEY } from "./first-read-hint";

afterEach(() => {
  cleanup();
  localStorage.clear();
});

const rect = (top: number, bottom: number) => ({ top, bottom, left: 0, right: 600 }) as DOMRect;

function fakes() {
  const area = document.createElement("div");
  area.getBoundingClientRect = () => rect(0, 800);
  const overlay = { screenBox: () => rect(100, 160), setHint: vi.fn() };
  const right = { container: { getBoundingClientRect: () => rect(0, 800) }, eventBus: { on: vi.fn(), off: vi.fn() } };
  const reader = { overlay, right, getSnapshot: () => ({ page: 1 }) } as unknown as Reader;
  const map = {
    onPage: () => [
      { id: "ngan", dst_text: "ngắn" },
      { id: "dai", dst_text: "chữ ".repeat(40) },
    ],
  } as unknown as ParagraphMap;
  return { area, overlay, reader, map };
}

const frame = () => act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));

describe("gợi ý lần đầu", () => {
  it("chỉ vào một đoạn dài đang thấy; bấm Đã hiểu thì thôi, lần sau không hiện nữa", async () => {
    const f = fakes();
    const view = render(<FirstReadHint reader={f.reader} area={f.area} map={f.map} visible used={false} />);
    await frame();
    expect(screen.getByRole("note").textContent).toContain("Bấm vào một đoạn bất kỳ");
    expect(f.overlay.setHint).toHaveBeenLastCalledWith("dai");
    fireEvent.click(screen.getByRole("button", { name: "Đã hiểu" }));
    expect(screen.queryByRole("note")).toBeNull();
    expect(f.overlay.setHint).toHaveBeenLastCalledWith(null);
    expect(localStorage.getItem(HINT_KEY)).toBe("1");
    view.unmount();
    render(<FirstReadHint reader={f.reader} area={f.area} map={f.map} visible used={false} />);
    await frame();
    expect(screen.queryByRole("note")).toBeNull();
  });

  it("đã bấm vào một đoạn thì không cần gợi ý nữa", async () => {
    const f = fakes();
    const view = render(<FirstReadHint reader={f.reader} area={f.area} map={f.map} visible used={false} />);
    await frame();
    view.rerender(<FirstReadHint reader={f.reader} area={f.area} map={f.map} visible used />);
    expect(screen.queryByRole("note")).toBeNull();
    expect(localStorage.getItem(HINT_KEY)).toBe("1");
  });
});
