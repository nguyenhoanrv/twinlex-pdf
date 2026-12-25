// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { PDFDocumentProxy } from "pdfjs-dist";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../../library/doc-cover", () => ({
  CANVAS_MAX_BYTES: 32 * 1024 * 1024,
  COVER_TIMEOUT_MS: 15_000,
  covers: { peek: vi.fn(() => ({ status: "ok", url: "blob:bia", author: null })) },
}));

import type { Reader } from "../../pdf/reader";
import { settle } from "../../test/fake-assist";
import type { Highlight } from "../../translate/sidecar";
import type { ThumbLoader } from "./page-thumbs";
import { flagsOf, type PageMarks, PagesTab } from "./pages-tab";
import { giveTabsHeight, withState } from "./test-utils";

/** Fake IntersectionObserver: a cell renders its image only when the test reports it entering the viewport. */
const observed: { el: Element; fire: () => void }[] = [];
class FakeObserver {
  constructor(private readonly cb: IntersectionObserverCallback) {}
  observe(el: Element) {
    observed.push({
      el,
      fire: () => this.cb([{ isIntersecting: true, target: el } as IntersectionObserverEntry], this as unknown as IntersectionObserver),
    });
  }
  disconnect() {}
}
vi.stubGlobal("IntersectionObserver", FakeObserver);

giveTabsHeight();

afterEach(() => {
  cleanup();
  observed.length = 0;
});

const hl = (id: string, page: number, color: Highlight["color"]): Highlight => ({
  id,
  paragraph_id: "p",
  side: "dst",
  page,
  color,
  rects: [],
  text: "t",
  offset: 0,
  created_at: "",
});

function fakeReader(numPages: number) {
  const doc = { numPages, fingerprints: ["f"] } as unknown as PDFDocumentProxy;
  const snap = { page: 2, pages: numPages, scale: 1, syncOn: true, docs: 1 };
  return {
    left: { doc },
    right: { doc: null },
    goToPage: vi.fn(),
    overlay: { flashPage: vi.fn() },
    subscribe: () => () => undefined,
    getSnapshot: () => snap,
  } as unknown as Reader & { goToPage: ReturnType<typeof vi.fn>; overlay: { flashPage: ReturnType<typeof vi.fn> } };
}

const loader = (): ThumbLoader & { load: ReturnType<typeof vi.fn> } =>
  ({ load: vi.fn(async (_d: PDFDocumentProxy, p: number) => `blob:${p}`), peek: () => undefined }) as never;

const marks: PageMarks = {
  highlights: [hl("a", 1, "red"), hl("b", 1, "yellow"), hl("c", 1, "red"), hl("d", 3, "green")],
  editedPages: new Set([3]),
  rejectedPages: new Set([2]),
  checkPages: new Set([2]),
};

describe("tab Các trang", () => {
  it("dấu của trang: màu theo thứ tự cố định, không lặp", () => {
    expect(flagsOf(marks, 1)).toEqual({ colors: ["yellow", "red"], highlights: 3, edited: false, rejected: false, check: false });
    expect(flagsOf(marks, 2)).toMatchObject({ colors: [], rejected: true, check: true });
  });

  it("lưới ảnh có số trang, chấm đúng màu, nhãn đã sửa và bị từ chối, chấm cần kiểm tra, chú giải; bấm để tới", async () => {
    const reader = fakeReader(3);
    const l = loader();
    render(withState(<PagesTab reader={reader} side="left" marks={marks} loader={l} />, { doc: { path: "/a/b.pdf" } }));
    await act(() => settle());
    const grid = screen.getByRole("list", { name: "Các trang" });
    const buttons = within(grid).getAllByRole("button");
    expect(buttons).toHaveLength(3);
    // page 1 reuses the Library cover, not re-rendered
    expect(buttons[0].querySelector("img")?.getAttribute("src")).toBe("blob:bia");
    // lazy rendering: nothing is rendered before entering the viewport
    expect(l.load).not.toHaveBeenCalled();
    await act(async () => {
      observed.forEach((o) => o.fire());
      await settle();
    });
    expect(l.load.mock.calls.map((c) => c[1])).toEqual([2, 3]);
    expect(buttons[2].querySelector("img")?.getAttribute("src")).toBe("blob:3");
    expect(buttons[0].getAttribute("aria-label")).toBe("Trang 1, 3 highlight");
    expect([...buttons[0].querySelectorAll("[data-dot]")].map((e) => e.getAttribute("data-dot"))).toEqual(["yellow", "red"]);
    expect(buttons[0].querySelector("[data-dot=red]")?.className).toContain("bg-hl-red");
    expect(buttons[1].getAttribute("aria-current")).toBe("page");
    expect(buttons[1].textContent).toContain("bị từ chối");
    expect(buttons[1].querySelector("[data-dot=check]")).toBeTruthy();
    expect(buttons[2].textContent).toContain("đã sửa");
    const legend = screen.getByLabelText("Chú giải").textContent ?? "";
    for (const word of ["Ý chính", "Cần xem lại", "Dịch sai", "Ghi nhớ", "Cần kiểm tra"]) expect(legend).toContain(word);
    fireEvent.click(buttons[2]);
    expect(reader.goToPage).toHaveBeenCalledWith(3);
    expect(reader.overlay.flashPage).toHaveBeenCalledWith(3);
  });

  it("chuột phải ảnh trang: Dịch lại trang này… cho trang đã dịch, Dịch trang này… cho trang chưa dịch; chọn thì mở hộp Dịch đúng trang", async () => {
    const onTranslatePage = vi.fn();
    const translation = {
      mono: "/a/b-vi/b.vi.mono.pdf",
      date: "",
      result: {
        status: "ok",
        input: "/a/b.pdf",
        out_dir: "/a/b-vi",
        pages: "1-2",
        outputs: [],
        finished_at: "",
        run_id: "r",
        run_ids: ["r"],
        title: null,
        title_vi: null,
      },
    };
    render(
      withState(<PagesTab reader={fakeReader(3)} side="left" marks={marks} loader={loader()} onTranslatePage={onTranslatePage} />, {
        doc: { path: "/a/b.pdf" },
        translation,
      } as never),
    );
    await act(() => settle());
    const buttons = within(screen.getByRole("list", { name: "Các trang" })).getAllByRole("button");
    fireEvent.contextMenu(buttons[1]);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Dịch lại trang này…" }));
    expect(onTranslatePage).toHaveBeenCalledWith(2);
    fireEvent.contextMenu(buttons[2]);
    expect(await screen.findByRole("menuitem", { name: "Dịch trang này…" })).toBeTruthy();
  });

  it("chuột phải khoảng trống giữa các ảnh trang không mở menu rỗng", async () => {
    render(
      withState(<PagesTab reader={fakeReader(3)} side="left" marks={marks} loader={loader()} onTranslatePage={vi.fn()} />, {
        doc: { path: "/a/b.pdf" },
      }),
    );
    await act(() => settle());
    fireEvent.contextMenu(screen.getByRole("list", { name: "Các trang" }));
    await act(() => settle());
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("không có lối dịch thì chuột phải không mở menu", async () => {
    render(withState(<PagesTab reader={fakeReader(2)} side="left" marks={marks} loader={loader()} />, { doc: { path: "/a/b.pdf" } }));
    await act(() => settle());
    fireEvent.contextMenu(within(screen.getByRole("list", { name: "Các trang" })).getAllByRole("button")[0]);
    await act(() => settle());
    expect(screen.queryByRole("menuitem")).toBeNull();
  });
});
