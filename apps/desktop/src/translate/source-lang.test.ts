import { describe, expect, it } from "vitest";
import cases from "../../../../packages/contracts/fixtures/source-lang-cases.json";
import { detect, detectCounts, detectPages, NO_COUNTS, scriptCounts, sourceLangOf } from "./source-lang";

describe("nhận ngôn ngữ nguồn", () => {
  // same case file as the core's packages/core/tests/test_source_lang.py
  for (const c of cases.cases) {
    it(`ca '${c.name}' -> ${c.expect}`, () => {
      expect(detect(c.text)).toBe(c.expect);
    });
  }

  it("nhiều chữ Hán không có kana được đánh dấu ambiguousCjk", () => {
    const zh = cases.cases.find((c) => c.name.startsWith("kanji only"))!;
    expect(detectCounts(scriptCounts(zh.text)).ambiguousCjk).toBe(true);
  });

  it("đếm kana, kanji và Latin (ー là kana)", () => {
    expect(scriptCounts("APIの設計ー")).toEqual({ kana: 2, kanji: 2, latin: 3 });
  });

  it("detectPages bỏ trang ít chữ và dừng khi đủ chữ", () => {
    const ja = scriptCounts(cases.cases[0]!.text);
    expect(
      detectPages([
        { chars: 10, script: NO_COUNTS },
        { chars: 300, script: ja },
      ]).lang,
    ).toBe("ja");
    expect(detectPages([{ chars: 10, script: ja }]).lang).toBeNull();
  });

  it("sourceLangOf: thiếu khóa là tiếng Anh", () => {
    expect(sourceLangOf({})).toBe("en");
    expect(sourceLangOf(null)).toBe("en");
    expect(sourceLangOf({ source_lang: "ja" })).toBe("ja");
    expect(sourceLangOf({ source_lang: "fr" })).toBe("en");
  });
});
