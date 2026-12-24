import { describe, expect, it } from "vitest";
import { tinyPage } from "./fixtures/tiny-pdf";
import { joinChunks } from "./overlay";
import { normalizeRotation, type Rotation, rotateBox } from "./parmap";
import {
  bestOccurrence,
  cleanText,
  findAll,
  findNearest,
  looseKey,
  occurrenceRects,
  type Span,
  spansFromTextContent,
  spansIn,
} from "./text-locate";

describe("loose matching", () => {
  it("ignores whitespace and line breaks, keeps a map back to the original", () => {
    const k = looseKey("ab c\nd");
    expect(k.key).toBe("abcd");
    expect(k.map).toEqual([0, 1, 3, 5]);
  });

  it("matches decomposed Vietnamese and ligatures", () => {
    const decomposed = "Tiếng Việt"; // NFD
    expect(findAll("Tiếng Việt là", decomposed)).toEqual([[0, 10]]);
    expect(findAll("the ﬁnal word", "final")).toEqual([[4, 8]]); // "ﬁ" is a single character
  });

  it("finds text broken across lines or mid-word by the text layer", () => {
    expect(findAll("representa- tion model", "representa-tion")).toEqual([[0, 16]]);
    expect(findAll("Trans former", "Transformer")).toEqual([[0, 12]]);
  });

  it("finds every occurrence and the nearest one", () => {
    const hay = "the cat and the dog and the bird";
    expect(findAll(hay, "the").map((m) => m[0])).toEqual([0, 12, 24]);
    expect(findNearest(hay, "the", 14)?.[0]).toBe(12);
    expect(findNearest(hay, "the", 100)?.[0]).toBe(24);
    expect(findNearest(hay, "the", -1)?.[0]).toBe(0);
    expect(findNearest(hay, "zebra", 0)).toBeNull();
    expect(findAll(hay, "   ")).toEqual([]);
  });

  it("handles characters outside the BMP", () => {
    expect(findAll("a 𝛼 b", "𝛼")).toEqual([[2, 4]]);
  });

  it("cleans selection text", () => {
    expect(cleanText("  a\n\n b\tc ")).toBe("a b c");
  });
});

describe("spans from PDF.js text content", () => {
  it("places items in the displayed frame for every rotation", async () => {
    for (const r of [0, 90, 180, 270] as Rotation[]) {
      const { viewport, content } = await tinyPage(r, [{ x: 100, y: 700, text: "Hello world" }]);
      const spans = spansFromTextContent(content.items, viewport);
      expect(spans).toHaveLength(1);
      // unrotated box of the text line: x 100..~199 out of 600, baseline y=700 out of 800
      const unrotated = spans.map((s) => s.box)[0];
      const expected = rotateBox(
        [100 / 600, (800 - 700 - 16) / 800, 198.9 / 600, (800 - 700 + 4) / 800],
        normalizeRotation(viewport.rotation),
      );
      unrotated.forEach((v, i) => expect(v).toBeCloseTo(expected[i], 3));
    }
  });

  it("skips empty and marked-content items", () => {
    const viewport = { width: 100, height: 100, convertToViewportPoint: (x: number, y: number) => [x, 100 - y] };
    const spans = spansFromTextContent(
      [
        { type: "beginMarkedContent" },
        { str: "", transform: [1, 0, 0, 1, 0, 0], width: 1, height: 1 },
        { str: "ok", transform: [10, 0, 0, 10, 10, 50], width: 20, height: 10 },
      ],
      viewport,
    );
    expect(spans.map((s) => s.text)).toEqual(["ok"]);
  });
});

describe("occurrence rects", () => {
  const spans: Span[] = [
    { text: "the cat ", box: [0.1, 0.1, 0.5, 0.12] },
    { text: "sat on the", box: [0.1, 0.13, 0.6, 0.15] },
    { text: " mat", box: [0.1, 0.16, 0.3, 0.18] },
  ];

  it("splits a span by character share", () => {
    const occ = occurrenceRects(spans, "cat");
    expect(occ).toHaveLength(1);
    const [x0, , x1] = occ[0][0];
    expect(x0).toBeCloseTo(0.1 + 0.4 * (4 / 8));
    expect(x1).toBeCloseTo(0.1 + 0.4 * (7 / 8));
  });

  it("spans several items", () => {
    const occ = occurrenceRects(spans, "the mat");
    expect(occ).toHaveLength(1);
    expect(occ[0]).toHaveLength(2);
  });

  it("chooses the occurrence the selection overlaps", () => {
    const occ = occurrenceRects(spans, "the");
    expect(occ).toHaveLength(2);
    expect(bestOccurrence(occ, [[0.45, 0.13, 0.6, 0.15]])).toBe(1);
    expect(bestOccurrence(occ, [[0.1, 0.1, 0.2, 0.12]])).toBe(0);
    expect(bestOccurrence(occ, [[0.9, 0.9, 1, 1]])).toBe(0);
  });

  it("keeps only spans inside the paragraph boxes", () => {
    expect(spansIn(spans, [[0, 0.125, 1, 0.2]]).map((s) => s.text)).toEqual(["sat on the", " mat"]);
  });
});

describe("joinChunks", () => {
  it("adds a space at line breaks only", () => {
    expect(
      joinChunks([
        { text: "Trans", top: 0.1 },
        { text: "former is", top: 0.1 },
        { text: "great", top: 0.12 },
      ]),
    ).toBe("Transformer is great");
    expect(joinChunks([])).toBe("");
  });
});

describe("chữ tiếng Nhật (tô sáng chéo, chọn chữ, tìm kiếm trên ô bản gốc)", () => {
  // src_text in paragraphs.json drops spaces at line breaks (core: strip_cjk_spaces); the pdf.js text layer may still have a space or newline there
  const srcText = "近年の大規模言語モデルの発展は目覚ましく、機械翻訳を含む技術は大きな進展を遂げている。";
  const layer = "近年の大規模言語モデルの発展は目覚ましく、機械 翻訳を含む技\n術は大きな進展を遂げている。";

  it("tìm chữ nguồn qua chỗ xuống dòng và dấu cách lạc trong text layer", () => {
    const [hit] = findAll(layer, srcText);
    expect(hit).toEqual([0, layer.length]);
    expect(findAll(layer, "機械翻訳")).toHaveLength(1);
    expect(layer.slice(...findAll(layer, "機械翻訳")[0]!)).toBe("機械 翻訳");
  });

  it("looseKey: chữ Nhật toàn chiều rộng và ký hiệu NFKC (Ａ → A, ４ → 4) khớp chữ thường", () => {
    expect(looseKey("ＡＰＩ の ４ 章").key).toBe("APIの4章");
    expect(findAll("第４章 まとめ", "第4章")).toHaveLength(1);
  });
});
