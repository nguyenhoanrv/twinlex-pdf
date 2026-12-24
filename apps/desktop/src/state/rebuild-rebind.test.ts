// Rebinding highlights after a rebuild (a manual paragraph edit): called exactly as use-reading does, with the OLD map to compare.
import { describe, expect, it, vi } from "vitest";
import fixture from "../pdf/fixtures/bert-paragraphs.json";
import { ParagraphMap, parseParagraphMap } from "../pdf/parmap";
import type { Highlight, ParagraphMapFile } from "../translate/sidecar";
import { rebindHighlights } from "./notes";

const oldFile = parseParagraphMap(fixture)!;
const oldMap = new ParagraphMap(oldFile);
const target = oldFile.paragraphs.find((p) => p.kind === "body" && p.dst_text.length > 80)!;
const other = oldFile.paragraphs.find((p) => p.kind === "body" && p.id !== target.id && p.dst_text.length > 40)!;

/** Map after the rebuild: only paragraph `target` has new translated text (the manual edit), new run baseline. */
function rebuilt(dst: string): ParagraphMap {
  const file: ParagraphMapFile = {
    ...oldFile,
    run_started_at: "sau-dung-lai",
    paragraphs: oldFile.paragraphs.map((p) => (p.id === target.id ? { ...p, dst_text: dst, dst_raw: dst } : p)),
  };
  return new ParagraphMap(file);
}

const hl = (id: string, side: "src" | "dst", paragraph: typeof target, text: string): Highlight => ({
  id,
  paragraph_id: paragraph.id,
  side,
  page: paragraph.page,
  rects: [[0.2, 0.3, 0.4, 0.32]],
  text,
  offset: (side === "src" ? paragraph.src_text : paragraph.dst_text).indexOf(text),
  color: "yellow",
  created_at: "t",
});

describe("bám lại highlight sau khi dựng lại", () => {
  it("chỉ highlight bên dịch của đoạn đã sửa bị đổi; chữ không còn thì thành cả đoạn và cần xem lại", async () => {
    const lost = hl("mat", "dst", target, target.dst_text.slice(10, 30));
    const keepOther = hl("khac", "dst", other, other.dst_text.slice(0, 15));
    const keepSrc = hl("goc", "src", target, target.src_text.slice(0, 12));
    const newMap = rebuilt("Đoạn này đã được người dùng viết lại hoàn toàn.");
    const pageText = vi.fn(async () => null);
    const r = await rebindHighlights([lost, keepOther, keepSrc], newMap, pageText, oldMap);
    expect(r.changed).toBe(true);
    const [a, b, c] = r.highlights;
    expect(a).toMatchObject({ id: "mat", needs_review: true, paragraph_id: target.id, page: target.page });
    expect(a.rects).toEqual(target.dst_boxes);
    expect(b).toBe(keepOther);
    expect(c).toBe(keepSrc);
    // only read the page text of the changed paragraph, translation side, once
    expect(pageText).toHaveBeenCalledTimes(1);
    expect(pageText).toHaveBeenCalledWith("dst", target.page);
  });

  it("không đổi chữ dịch (dựng lại chỉ vì thuật ngữ ở đoạn khác): không đụng tới, khỏi ghi file", async () => {
    const h = hl("x", "dst", target, target.dst_text.slice(5, 25));
    const pageText = vi.fn(async () => null);
    const r = await rebindHighlights([h], new ParagraphMap({ ...oldFile, run_started_at: "moi" }), pageText, oldMap);
    expect(r.changed).toBe(false);
    expect(r.highlights[0]).toBe(h);
    expect(pageText).not.toHaveBeenCalled();
  });

  it("chạy lại lần nữa với cùng bản đồ: không đổi thêm (không gắn cần xem lại hai lần)", async () => {
    const newMap = rebuilt("Viết lại.");
    const first = await rebindHighlights([hl("mat", "dst", target, target.dst_text.slice(10, 30))], newMap, async () => null, oldMap);
    const again = await rebindHighlights(first.highlights, newMap, async () => null, newMap);
    expect(again.changed).toBe(false);
  });
});
