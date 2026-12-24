import type { PDFDocumentProxy } from "pdfjs-dist";
import { describe, expect, it, vi } from "vitest";
import toc from "./fixtures/optimization-toc.json";
import fixture from "./fixtures/titled-paragraphs.json";
import { headingsFromText, loadReaderOutline, type OutlineNode, outlineFromTitles, sectionDepth, type TextItemLike } from "./outline";
import { fromRanges } from "./page-set";
import { ParagraphMap, parseParagraphMap } from "./parmap";

const map = () => new ParagraphMap(parseParagraphMap(fixture)!);
const all = () => true;
/** Outline tree reduced to [title, page, children] for comparison. */
type Shape = [string, number | null, Shape[]];
const shape = (nodes: OutlineNode[]): Shape[] => nodes.map((n) => [n.title, n.page, shape(n.children)]);

/** Horizontal text item of size `size` at height `y` (PDF origin at bottom left). */
const text = (str: string, size: number, y: number): TextItemLike => ({ str, transform: [size, 0, 0, size, 72, y] });
/** Text item rotated vertically by 90° (like the arXiv stamp in the left margin). */
const vertical = (str: string, size: number): TextItemLike => ({ str, transform: [0, size, -size, 0, 30, 200] });
const body = (y: number) => text("Đây là một dòng thân bài đủ dài để làm cỡ chữ chính của trang.", 10, y);

describe("sectionDepth", () => {
  it("đọc cấp theo số mục; chữ cái chỉ khi có số con", () => {
    expect(sectionDepth("3 Model Architecture")).toBe(1);
    expect(sectionDepth("3.1 Encoder")).toBe(2);
    expect(sectionDepth("3.2.1. Scaled")).toBe(3);
    expect(sectionDepth("A.1 Proofs")).toBe(2);
    expect(sectionDepth("A Simple Model")).toBeNull();
    expect(sectionDepth("Abstract")).toBeNull();
    expect(sectionDepth("2017 was a year")).toBeNull();
  });
});

describe("outlineFromTitles", () => {
  it("dựng cây từ các đoạn layout_label title, tên là bản dịch, đủ mục con theo số mục", () => {
    expect(shape(outlineFromTitles(map().file.paragraphs, all))).toEqual([
      ["Chú ý là tất cả những gì bạn cần", 1, []],
      ["Tóm tắt", 1, []],
      ["1 Giới thiệu", 2, []],
      ["2 Bối cảnh", 2, []],
      [
        "3 Kiến trúc mô hình",
        3,
        [
          ["3.1 Chồng bộ mã hóa và giải mã", 3, []],
          ["3.2 Cơ chế chú ý", 4, [["3.2.1 Chú ý tích vô hướng có co giãn", 4, []]]],
        ],
      ],
      ["4 Vì sao tự chú ý", 5, []],
      ["Tài liệu tham khảo", 6, []],
    ]);
  });

  it("mỗi mục giữ mã đoạn để nhảy đúng chỗ; chú thích hình và thân bài không vào mục lục", () => {
    const nodes = outlineFromTitles(map().file.paragraphs, all);
    expect(nodes[0].paragraphId).toBe("p1-01-aaaaaa");
    expect(JSON.stringify(nodes)).not.toContain("Hình 1");
  });

  it("chỉ lấy trang đã dịch", () => {
    const pages = fromRanges([[1, 2]]);
    const nodes = outlineFromTitles(map().file.paragraphs, (p) => pages.some(([a, b]) => p >= a && p <= b));
    expect(nodes.map((n) => n.page)).toEqual([1, 1, 2, 2]);
  });

  it("không có đoạn nào gắn nhãn (bản đồ của lõi không gắn nhãn) thì rỗng", () => {
    const unlabeled = map().file.paragraphs.map((p) => ({ ...p, layout_label: null }));
    expect(outlineFromTitles(unlabeled, all)).toEqual([]);
  });
});

describe("headingsFromText", () => {
  it("dòng chữ lớn hơn thân bài là mục cấp 1; tiêu đề hai dòng gộp làm một", () => {
    const nodes = headingsFromText([
      { page: 1, items: [text("Chapter 1", 20, 700), text("Optimization", 20, 676), body(600), body(588), body(576)] },
      { page: 2, items: [body(700), text("1.1 ", 14, 650), text("A History", 14, 650), body(600), body(588)] },
    ]);
    expect(shape(nodes)).toEqual([
      ["Chapter 1 Optimization", 1, []],
      ["1.1 A History", 2, []],
    ]);
  });

  it("bỏ chữ xoay dọc (chữ lề của arXiv), chữ không có chữ cái và trang không có tiêu đề", () => {
    const nodes = headingsFromText([
      { page: 1, items: [vertical("arXiv:1706.03762v7 [cs.CL] 2 Aug 2023", 20), text("42", 24, 750), body(600), body(588)] },
      { page: 2, items: [body(700), body(688)] },
    ]);
    expect(nodes).toEqual([]);
  });

  it("không có chữ thì rỗng", () => {
    expect(headingsFromText([])).toEqual([]);
  });
});

/** Fake PDF.js: raw outline, and the text of each page. */
function fakeDoc(outline: unknown[] | null, pages: Record<number, TextItemLike[]> = {}, numPages = 6) {
  const getPage = vi.fn(async (n: number) => ({ getTextContent: async () => ({ items: pages[n] ?? [] }), view: [0, 0, 600, 800] }));
  const doc = { numPages, getOutline: async () => outline, getPage, getDestination: async () => null, getPageIndex: async () => 0 };
  return { doc: doc as unknown as PDFDocumentProxy, getPage };
}

describe("loadReaderOutline", () => {
  it("PDF có outline sẵn (optimization.pdf): dùng outline đó, không tự tạo và không đọc chữ trang nào", async () => {
    const raw = (nodes: OutlineNode[]): unknown[] =>
      nodes.map((n) => ({ title: n.title, dest: n.page === null ? null : [n.page - 1], items: raw(n.children) }));
    const { doc, getPage } = fakeDoc(raw(toc.outline as OutlineNode[]), {}, toc.numPages);
    const got = await loadReaderOutline(null, doc, { map: map(), translated: null });
    expect(got.generated).toBe(false);
    expect(shape(got.nodes)).toEqual(shape(toc.outline as OutlineNode[]));
    expect(getPage).not.toHaveBeenCalled();
  });

  it("không có outline: trang đã dịch lấy tiêu đề từ bản đồ, trang chưa dịch dò cỡ chữ; ghi là tự tạo", async () => {
    const { doc, getPage } = fakeDoc(null, { 5: [text("Untranslated Chapter", 18, 700), body(600), body(588)], 6: [body(700)] });
    const got = await loadReaderOutline(null, doc, { map: map(), translated: fromRanges([[1, 4]]) });
    expect(got.generated).toBe(true);
    expect(got.nodes.map((n) => [n.title, n.page])).toEqual([
      ["Chú ý là tất cả những gì bạn cần", 1],
      ["Tóm tắt", 1],
      ["1 Giới thiệu", 2],
      ["2 Bối cảnh", 2],
      ["3 Kiến trúc mô hình", 3],
      ["Untranslated Chapter", 5],
    ]);
    expect(getPage.mock.calls.map(([n]) => n)).toEqual([5, 6]);
  });

  it("không có bản dịch: dò cỡ chữ trên cả tài liệu; không có gì thì rỗng và không ghi tự tạo", async () => {
    const { doc } = fakeDoc(null, { 1: [body(700), body(688)] }, 2);
    expect(await loadReaderOutline(null, doc, { map: null, translated: null })).toEqual({ nodes: [], generated: false });
  });
});
