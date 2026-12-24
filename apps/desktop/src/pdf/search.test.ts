import { describe, expect, it } from "vitest";
import { pageResults, Search, type SearchPane } from "./search";
import type { PdfPane } from "./viewer";

type Handler = (e: never) => void;

/** Fake frame: event bus, the pdf.js find controller (matches, selected match) and a document with per-page text. */
function fakePane(pages: string[][]) {
  const handlers = new Map<string, Handler[]>();
  const dispatched: { name: string; type?: string; findPrevious?: boolean; matchDiacritics?: boolean }[] = [];
  const findController = { selected: { pageIdx: -1, matchIdx: -1 }, pageMatches: [] as number[][], pageMatchesLength: [] as number[][] };
  const doc = {
    getPage: async (n: number) => ({ getTextContent: async () => ({ items: pages[n - 1].map((str) => ({ str, hasEOL: true })) }) }),
  };
  const pane = {
    eventBus: {
      on: (name: string, fn: Handler) => handlers.set(name, [...(handlers.get(name) ?? []), fn]),
      dispatch: (name: string, e: { type?: string; findPrevious?: boolean; matchDiacritics?: boolean }) =>
        dispatched.push({ name, type: e.type, findPrevious: e.findPrevious, matchDiacritics: e.matchDiacritics }),
    },
    findController,
    doc,
    viewer: { currentPageNumber: 1 },
  };
  const emit = (name: string, e: unknown) => (handlers.get(name) ?? []).forEach((fn) => fn(e as never));
  return { pane: pane as unknown as PdfPane, raw: pane, dispatched, findController, emit };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

function setup() {
  const left = fakePane([["Attention is all you need"], ["no match"], ["self-attention layer", "and attention heads"]]);
  const right = fakePane([["Chú ý là tất cả"]]);
  const search = new Search({ left: left.pane, right: right.pane } as Record<SearchPane, PdfPane>);
  return { search, left, right };
}

describe("pageResults", () => {
  it("trích đoạn quanh chỗ khớp, gộp khoảng trắng và đánh dấu chỗ cắt", () => {
    const text = "a".repeat(60) + "\nkey" + "\n" + "b".repeat(100);
    const [r] = pageResults(4, text, [61], [3]);
    expect(r).toMatchObject({ page: 4, index: 0, match: "key" });
    expect(r.before.startsWith("…")).toBe(true);
    expect(r.before.endsWith("a ")).toBe(true);
    expect(r.after.startsWith(" b")).toBe(true);
    expect(r.after.endsWith("…")).toBe(true);
  });
});

describe("Search", () => {
  it("danh sách kết quả lấy từ chỗ khớp của pdf.js, theo trang, kèm trích đoạn; chỗ đang chọn được đánh dấu", async () => {
    const { search, left } = setup();
    search.find("attention", "left");
    expect(left.dispatched[left.dispatched.length - 1]).toMatchObject({ name: "find", type: "", matchDiacritics: false });
    // page 3 text is "self-attention layer\nand attention heads\n"
    left.findController.pageMatches = [[0], [], [5, 25]];
    left.findController.pageMatchesLength = [[9], [], [9, 9]];
    left.findController.selected = { pageIdx: 0, matchIdx: 0 };
    left.emit("updatefindcontrolstate", { state: 0, matchesCount: { current: 1, total: 3 } });
    await tick();
    await tick();
    const snap = search.getSnapshot();
    expect(snap.status).toBe("found");
    expect(snap.results.map((r) => [r.page, r.index, r.match])).toEqual([
      [1, 0, "Attention"],
      [3, 0, "attention"],
      [3, 1, "attention"],
    ]);
    expect(snap.results[1]).toMatchObject({ before: "self-", after: " layer and attention heads" });
    expect(snap.active).toBe(0);
  });

  it("trước/sau đi qua pdf.js; bấm một kết quả ở trang khác thì mở trang đó, tìm lại từ đầu trang rồi bước tới đúng chỗ", async () => {
    const { search, left } = setup();
    search.find("attention", "left");
    left.findController.pageMatches = [[0], [], [5, 25]];
    left.findController.pageMatchesLength = [[9], [], [9, 9]];
    left.findController.selected = { pageIdx: 0, matchIdx: 0 };
    left.emit("updatefindcontrolstate", { state: 0, matchesCount: { current: 1, total: 3 } });
    await tick();
    await tick();
    left.dispatched.length = 0;
    search.next();
    search.prev();
    expect(left.dispatched).toEqual([
      expect.objectContaining({ type: "again", findPrevious: false }),
      expect.objectContaining({ type: "again", findPrevious: true }),
    ]);
    left.dispatched.length = 0;
    search.select(2);
    expect(left.raw.viewer.currentPageNumber).toBe(3);
    expect(left.dispatched).toEqual([expect.objectContaining({ type: "" })]);
    // pdf.js selects the first match on page 3, then the app steps one more
    left.findController.selected = { pageIdx: 2, matchIdx: 0 };
    left.emit("updatefindcontrolstate", { state: 0, matchesCount: { current: 2, total: 3 } });
    expect(left.dispatched.slice(1)).toEqual([expect.objectContaining({ type: "again", findPrevious: false })]);
    left.findController.selected = { pageIdx: 2, matchIdx: 1 };
    left.emit("updatefindcontrolstate", { state: 0, matchesCount: { current: 3, total: 3 } });
    expect(left.dispatched).toHaveLength(2);
    expect(search.getSnapshot().active).toBe(2);
    // same page: just step back
    left.dispatched.length = 0;
    search.select(1);
    expect(left.dispatched).toEqual([expect.objectContaining({ type: "again", findPrevious: true })]);
  });

  it("không thấy: trạng thái empty, danh sách rỗng; khung dịch khớp đúng dấu", async () => {
    const { search, right } = setup();
    search.find("xyz", "right");
    expect(right.dispatched[right.dispatched.length - 1]).toMatchObject({ type: "", matchDiacritics: true });
    right.emit("updatefindcontrolstate", { state: 1, matchesCount: { current: 0, total: 0 } });
    await tick();
    expect(search.getSnapshot()).toMatchObject({ status: "empty", results: [], active: -1 });
    search.clear();
    expect(search.getSnapshot()).toMatchObject({ query: "", status: "idle", results: [] });
  });
});
