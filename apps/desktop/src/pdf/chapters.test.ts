import { describe, expect, it } from "vitest";
import { buildChapters, type Chapter, chapterOf, chapterSet, chapterStatus, FRONT_MATTER_TITLE } from "./chapters";
import fixture from "./fixtures/optimization-toc.json";
import type { OutlineNode } from "./outline";
import { emptySet, fromRanges } from "./page-set";

const outline = fixture.outline as OutlineNode[];
const chapters = buildChapters(outline, fixture.numPages);
const top = (title: string): Chapter => chapters.find((c) => c.title === title)!;
const child = (parent: string, title: string): Chapter => top(parent).children.find((c) => c.title === title)!;

describe("buildChapters trên mục lục của optimization.pdf", () => {
  it("phần đầu sách là chương giả trang 1–14 (trước mục đầu tiên ở trang 15)", () => {
    expect(chapters[0]).toMatchObject({ id: "front", title: FRONT_MATTER_TITLE, start: 1, end: 14 });
    expect(chapters[1]).toMatchObject({ title: "Preface", start: 15, end: 18 });
  });
  it("chương 1 (Introduction) phủ 21–42 và chương 2 phủ 43–62", () => {
    expect(top("Introduction")).toMatchObject({ start: 21, end: 42 });
    expect(top("Derivatives and Gradients")).toMatchObject({ start: 43, end: 62 });
    expect(top("Bracketing")).toMatchObject({ start: 63, end: 80 });
  });
  it("hai mục cấp 2 cùng bắt đầu ở trang 30: cả hai đều có trang 30", () => {
    const minima = child("Introduction", "Minima");
    const optimality = child("Introduction", "Optimality Conditions");
    expect(minima).toMatchObject({ start: 30, end: 30 });
    expect(optimality).toMatchObject({ start: 30, end: 33 });
    expect(child("Introduction", "Exercises")).toMatchObject({ start: 40, end: 42 });
  });
  it("mục cuối phủ tới hết sách", () => {
    expect(top("Index")).toMatchObject({ start: 627, end: 634 });
    expect(chapters[chapters.length - 1].end).toBe(634);
  });
  it("mọi trang thuộc ít nhất một chương, và các chương cấp 1 phủ khít cả sách", () => {
    const covered = new Set<number>();
    for (const c of chapters) for (let p = c.start; p <= c.end; p++) covered.add(p);
    expect(covered.size).toBe(634);
  });
  it("id ổn định theo đường đi trong cây", () => {
    expect(top("Introduction").id).toBe("2");
    expect(child("Introduction", "Minima").id).toBe("2.4");
  });
});

describe("buildChapters: ca biên", () => {
  const n = (title: string, page: number | null, extra: Partial<OutlineNode> = {}): OutlineNode => ({
    title,
    page,
    children: [],
    ...extra,
  });
  it("bỏ mục không có trang hay có trang ngoài khoảng; con của mục bị bỏ được đưa lên", () => {
    const tree = [n("A", 1), { ...n("Hỏng", null), children: [n("Con", 20)] }, n("Ngoài", 999), n("B", 50)];
    const out = buildChapters(tree, 100);
    expect(out.map((c) => [c.title, c.start, c.end])).toEqual([
      ["A", 1, 19],
      ["Con", 20, 49],
      ["B", 50, 100],
    ]);
  });
  it("mục kế bắt đầu giữa trang thì trang đó thuộc cả hai mục", () => {
    const out = buildChapters([n("A", 1), n("B", 10, { midPage: true }), n("C", 20)], 30);
    expect(out.map((c) => [c.title, c.start, c.end])).toEqual([
      ["A", 1, 10],
      ["B", 10, 19],
      ["C", 20, 30],
    ]);
    const front = buildChapters([n("A", 5, { midPage: true })], 30);
    expect(front[0]).toMatchObject({ title: FRONT_MATTER_TITLE, start: 1, end: 5 });
  });
  it("mục lục rỗng thì không có chương", () => {
    expect(buildChapters([], 10)).toEqual([]);
    expect(buildChapters([n("X", null)], 10)).toEqual([]);
  });
  it("mục đầu ở trang 1 thì không có phần đầu sách", () => {
    expect(buildChapters([n("A", 1), n("B", 5)], 9).map((c) => c.title)).toEqual(["A", "B"]);
  });
});

describe("trạng thái và tra cứu", () => {
  const intro = top("Introduction");
  it("chapterStatus theo tập trang đã dịch", () => {
    expect(chapterStatus(intro, emptySet)).toBe("none");
    expect(chapterStatus(intro, fromRanges([[21, 42]]))).toBe("done");
    expect(chapterStatus(intro, fromRanges([[21, 30]]))).toBe("partial");
    expect(chapterStatus(intro, fromRanges([[43, 62]]))).toBe("none");
    expect(chapterSet(intro)).toEqual([[21, 42]]);
  });
  it("chapterOf: chương chứa trang; trang chung của hai mục thuộc mục sau", () => {
    expect(chapterOf(chapters, 30)?.title).toBe("Introduction");
    expect(chapterOf(chapters, 5)?.title).toBe(FRONT_MATTER_TITLE);
    expect(chapterOf(chapters, 700)).toBeNull();
    expect(chapterOf(top("Introduction").children, 30)?.title).toBe("Optimality Conditions");
  });
});
