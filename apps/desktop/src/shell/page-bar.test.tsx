// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Overlay } from "../pdf/overlay";
import type { Reader, ReaderSnapshot } from "../pdf/reader";
import type { SyncScroll } from "../pdf/sync-scroll";
import type { PdfPane } from "../pdf/viewer";
import { PAGE_BAR_IDLE_MS, PageBar } from "./page-bar";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function fakeReader(snap: Partial<ReaderSnapshot> = {}) {
  const value: ReaderSnapshot = { page: 3, pages: 10, scale: 1.25, syncOn: true, docs: 1, ...snap };
  const reader = {
    subscribe: () => () => undefined,
    getSnapshot: () => value,
    goToPage: vi.fn(),
    zoomBy: vi.fn(),
    setZoom: vi.fn(),
    setSync: vi.fn(),
  };
  // only the parts the page bar uses
  return reader as typeof reader & Reader;
}

function Area({ reader }: { reader: Reader }) {
  const [area, setArea] = useState<HTMLDivElement | null>(null);
  return (
    <div ref={setArea}>
      <div data-testid="scroller" />
      <PageBar reader={reader} area={area} canSync />
    </div>
  );
}

const bar = () => screen.getByRole("toolbar", { name: "Trang và thu phóng" });

describe("thanh trang", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  it("dải trang: mỗi vạch là một trang, bấm thì tới trang đó", () => {
    const reader = fakeReader();
    render(<PageBar reader={reader} area={null} canSync={false} isPageDone={(page) => page <= 4} />);
    fireEvent.click(screen.getByTitle("Trang 7"));
    expect(reader.goToPage).toHaveBeenCalledWith(7);
  });

  it("ẩn khi đang cuộn, hiện lại sau khi ngừng cuộn", () => {
    render(<Area reader={fakeReader()} />);
    expect(bar().dataset.hidden).toBe("false");
    act(() => void fireEvent.scroll(screen.getByTestId("scroller")));
    expect(bar().dataset.hidden).toBe("true");
    act(() => vi.advanceTimersByTime(PAGE_BAR_IDLE_MS - 100));
    // scrolling again: the count restarts
    act(() => void fireEvent.scroll(screen.getByTestId("scroller")));
    act(() => vi.advanceTimersByTime(PAGE_BAR_IDLE_MS - 100));
    expect(bar().dataset.hidden).toBe("true");
    act(() => vi.advanceTimersByTime(100));
    expect(bar().dataset.hidden).toBe("false");
  });

  it("rê chuột xuống đáy vùng đọc thì hiện lại ngay", () => {
    render(<Area reader={fakeReader()} />);
    act(() => void fireEvent.scroll(screen.getByTestId("scroller")));
    expect(bar().dataset.hidden).toBe("true");
    act(() => void fireEvent.mouseMove(screen.getByTestId("scroller"), { clientY: 0 }));
    expect(bar().dataset.hidden).toBe("false");
  });

  it("không ẩn khi focus đang ở trong thanh", () => {
    render(<Area reader={fakeReader()} />);
    act(() => screen.getByRole("textbox", { name: "Số trang" }).focus());
    act(() => void fireEvent.scroll(screen.getByTestId("scroller")));
    expect(bar().dataset.hidden).toBe("false");
  });

  it("trang trước, trang sau, ô số trang, zoom và vừa khung", () => {
    const reader = fakeReader();
    render(<Area reader={reader} />);
    fireEvent.click(screen.getByRole("button", { name: "Trang sau" }));
    fireEvent.click(screen.getByRole("button", { name: "Trang trước" }));
    expect(reader.goToPage.mock.calls).toEqual([[4], [2]]);
    fireEvent.click(screen.getByRole("button", { name: /Thu phóng 125%/ }));
    expect(reader.setZoom).toHaveBeenCalledWith("page-width");
    fireEvent.click(screen.getByRole("button", { name: "Phóng to" }));
    expect(reader.zoomBy).toHaveBeenCalledWith(1);
    fireEvent.click(screen.getByRole("button", { name: "Cuộn đồng bộ hai khung" }));
    expect(reader.setSync).toHaveBeenCalledWith(false);
  });

  it("chưa mở tài liệu thì không hiện", () => {
    render(<Area reader={fakeReader({ page: 0, pages: 0 })} />);
    expect(screen.queryByRole("toolbar")).toBeNull();
  });
});

describe("lớp pt-ui của thanh trang", () => {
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

  it("thả chuột lên thanh trang không đọc lại vùng chọn", async () => {
    render(<Area reader={fakeReader()} />);
    const overlay = new Overlay({ src: fakePane(), dst: fakePane() }, { scrollPane: () => undefined } as unknown as SyncScroll);
    const spy = vi.spyOn(overlay, "readSelection");
    const plain = screen.getByTestId("scroller");
    for (const target of [bar(), screen.getByRole("button", { name: "Trang sau" }), plain])
      target.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, button: 0 }));
    await act(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });
    overlay.destroy();
    // only the release over a normal area (control case) reads the selection
    expect(spy).toHaveBeenCalledTimes(1);
  });
});
