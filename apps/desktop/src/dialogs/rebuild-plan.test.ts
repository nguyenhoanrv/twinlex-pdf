import { describe, expect, it } from "vitest";
import { ParagraphMap } from "../pdf/parmap";
import type { ParagraphRecord, UserTerm } from "../translate/sidecar";
import { type RebuildItem, summarize, termsIn } from "./rebuild-plan";

const term = (source: string): UserTerm => ({ source, target: `[VI] ${source}` });
/** The sources found in `text`, from a glossary holding exactly `sources`. */
const found = (text: string, ...sources: string[]) => termsIn(text, sources.map(term), []).map((t) => t.source);

describe("termsIn: thuật ngữ có trong đoạn", () => {
  it("thuật ngữ ngắn không khớp ở giữa một từ", () => {
    expect(found("screen-time after self-reported sleeping hours", "AF")).toEqual([]);
    expect(found("models fail on html pages", "AI", "ML")).toEqual([]);
    expect(found("patients with AF after surgery", "AF")).toEqual(["AF"]);
  });

  it("thuật ngữ nhiều từ, không phân biệt hoa thường", () => {
    expect(found("Scaled Dot-Product Attention is fast.", "dot-product attention", "attention head")).toEqual(["dot-product attention"]);
  });

  it("thuật ngữ đứng cạnh dấu câu, gạch nối hoặc ở đầu, cuối đoạn", () => {
    for (const text of ["AF", "(AF)", "AF, then", "“AF”", "risk of AF.", "AF/flutter", "AF-related", "non-AF", "AF's"])
      expect(found(text, "AF"), text).toEqual(["AF"]);
  });

  it("nhận dạng số nhiều; số nhiều của chữ viết tắt phải viết hoa phần viết tắt", () => {
    expect(found("two networks and three batches", "network", "batch")).toEqual(["network", "batch"]);
    expect(found("LLMs are large", "LLM")).toEqual(["LLM"]);
    expect(found("each model uses its own data", "IT", "US")).toEqual([]);
  });

  it("thuật ngữ tiếng Nhật khớp cả khi dính liền chữ khác", () => {
    expect(found("本研究では機械翻訳モデルを用いる。", "機械翻訳", "モデル", "音声認識")).toEqual(["機械翻訳", "モデル"]);
    expect(found("このAPIの設計とAI技術", "API", "AI技術", "PI")).toEqual(["API", "AI技術"]);
    expect(found("機械翻訳を使う", "機械 翻訳")).toEqual(["機械 翻訳"]);
  });

  it("thuật ngữ có ký hiệu hoặc chữ số", () => {
    expect(found("written in C++, not Objective-C++.", "C++")).toEqual(["C++"]);
    expect(found("patients (n = 136) were", "n = 136", "n = 13", "= 136")).toEqual(["n = 136", "= 136"]);
    expect(found("a.b (x) [y] $z^2 \\d", ".", "(x)", "[y]", "$z^2", "\\d", "a|b", "*")).toEqual([".", "(x)", "[y]", "$z^2", "\\d"]);
  });

  it("bản của người dùng thắng bản trích tự động; thuật ngữ rỗng bị bỏ", () => {
    const user = [{ source: "Encoder", target: "khối mã hóa" }];
    expect(termsIn("The encoder reads.", [term("encoder"), term(" ")], user)).toEqual(user);
  });
});

describe("summarize: đếm đoạn chứa thuật ngữ đã đổi đúng như lõi sẽ dịch lại", () => {
  const paragraph = (id: string, src_raw: string): ParagraphRecord => ({
    id,
    page: 1,
    kind: "body",
    source_key: id,
    src_box: [0, 0, 1, 1],
    dst_boxes: [],
    src_raw,
    dst_raw: "",
    src_text: src_raw,
    dst_text: "",
  });
  const count = (source: string, ...texts: string[]) => {
    const paragraphs = texts.map((t, i) => paragraph(`p${i}`, t));
    const map = new ParagraphMap({ version: 1, source_pdf: "x.pdf", run_started_at: "t", paragraphs });
    const item: RebuildItem = { kind: "term", key: "t", source, change: "added", before: null, after: "x" };
    return summarize(map, [item], [], { history: [], model: null, review: false }).llm;
  };

  it("lõi so chuỗi con, nên đoạn chỉ trùng ở giữa từ vẫn được tính", () => {
    expect(count("AF", "patients with AF", "after surgery", "no match")).toBe(2);
  });

  it("thuật ngữ tiếng Nhật bị ngắt dòng ở giữa vẫn được tính", () => {
    expect(count("機械翻訳", "本研究では機械 翻訳を用いる", "機械 学習", "翻訳")).toBe(1);
  });
});
