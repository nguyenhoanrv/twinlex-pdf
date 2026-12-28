import { describe, expect, it } from "vitest";
import { ParagraphMap } from "../pdf/parmap";
import type { ParagraphRecord, UserTerm } from "../translate/sidecar";
import { type RebuildItem, summarize, termsIn } from "./rebuild-plan";

const term = (source: string): UserTerm => ({ source, target: `[VI] ${source}` });
/** The sources found in `text`, from a glossary holding exactly `sources`. */
const found = (text: string, ...sources: string[]) => termsIn(text, sources.map(term), []).map((t) => t.source);

describe("termsIn: thuật ngữ liệt kê cho một đoạn", () => {
  it("không liệt kê thuật ngữ chỉ trùng ở giữa từ khác", () => {
    expect(found("screen-time after self-reported sleeping hours", "AF", "self-report")).toEqual(["self-report"]);
    expect(found("a key factor in planning", "actor", "plan")).toEqual(["plan"]);
  });

  it("tiếng Nhật khớp khi dính liền chữ khác", () => {
    expect(found("本研究ではAPIと機械翻訳モデルを用いる。", "機械翻訳", "API", "音声認識")).toEqual(["機械翻訳", "API"]);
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

  it("thuật ngữ ngắn: đoạn chỉ trùng ở giữa từ khác không được tính", () => {
    expect(count("AF", "patients with AF", "after surgery", "no match")).toBe(1);
  });

  it("thuật ngữ dài: từ ghép chứa nó vẫn được tính", () => {
    expect(count("design", "the design", "redesign the process", "no match")).toBe(2);
  });

  it("thuật ngữ tiếng Nhật bị ngắt dòng ở giữa vẫn được tính", () => {
    expect(count("機械翻訳", "本研究では機械 翻訳を用いる", "機械 学習", "翻訳")).toBe(1);
  });
});
