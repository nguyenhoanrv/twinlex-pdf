// Broken data sets for the sidecar loaders. The results (snapshot) were pinned from the old hand-written type-checking code and kept unchanged when
// moving to zod, so a schema change that makes any item come out differently shows up immediately. The `sanitize*` functions must never throw.
import { describe, expect, it } from "vitest";
import { MAX_KEPT, sanitizeChat } from "./chat";
import { sanitizeOverrides, sanitizeUserTerms } from "./edits";
import { MAX_RECTS, sanitizeNotes } from "./notes";
import { sanitizeSettings } from "./settings";

const roots: unknown[] = [
  null,
  undefined,
  0,
  "x",
  [],
  {},
  { highlights: null },
  { highlights: "x" },
  { messages: 5 },
  { items: [] },
  { items: "x" },
  { items: null },
];
const hl = (o: Record<string, unknown> = {}) => ({
  id: "a",
  paragraph_id: "p",
  side: "src",
  page: 1,
  color: "yellow",
  rects: [[0, 0, 1, 1]],
  text: "t",
  offset: 3,
  created_at: "2026-01-01T00:00:00Z",
  ...o,
});
const highlightCases: unknown[] = [
  hl(),
  hl({ id: "" }),
  hl({ id: 5 }),
  hl({ id: undefined }),
  hl({ side: "mid" }),
  hl({ side: undefined }),
  hl({ page: 0 }),
  hl({ page: 1.5 }),
  hl({ page: "2" }),
  hl({ page: -1 }),
  hl({ page: 1e20 }),
  hl({ page: NaN }),
  hl({ created_at: undefined }),
  hl({ created_at: 5 }),
  hl({ paragraph_id: 5 }),
  hl({ paragraph_id: undefined }),
  hl({ text: null }),
  hl({ offset: NaN }),
  hl({ offset: "3" }),
  hl({ offset: -5 }),
  hl({ offset: Infinity }),
  hl({ note: "" }),
  hl({ note: "ghi chú" }),
  hl({ note: 5 }),
  hl({ needs_review: true }),
  hl({ needs_review: "true" }),
  hl({ needs_review: false }),
  hl({ rects: undefined }),
  hl({ rects: "x" }),
  hl({
    rects: [
      [0, 0, NaN, 1],
      [0.1, 0.2, 0.3, 0.4],
    ],
  }),
  hl({
    rects: [
      [-1, 2, 0.5, 5],
      [1, 2, 3],
    ],
  }),
  hl({ rects: [null, "x", [0, 0, 0, 0, 0]] }),
  hl({ rects: [[0, 0, Infinity, 1]] }),
  hl({ rects: Array.from({ length: MAX_RECTS + 20 }, (_, i) => [i / 1000, 0, 0.5, 0.5]) }),
  hl({ rects: [[0, 0, "1", 1]] }),
  hl({ extra: 1 }),
  null,
  undefined,
  7,
  "s",
  [],
  hl({ id: "dup" }),
  hl({ id: "dup", page: 2 }),
  hl({ id: "dup2", side: "x" }),
  hl({ id: "dup2" }),
  hl({ id: "tim", color: "purple" }),
  hl({ id: "khong-mau", color: undefined }),
  hl({ id: "xanh", color: "blue" }),
];
const chatCases: unknown[] = [
  { id: "c1", role: "user", content: "hi", created_at: "t" },
  { role: "user", content: "hi" },
  { id: "", role: "assistant", content: "" },
  { id: 5, role: "assistant", content: "x" },
  { id: "c", role: "system", content: "x" },
  { id: "c", role: "user", content: 5 },
  { id: "c", role: "user" },
  { id: "c", role: "user", content: "q", paragraph_id: "p", quote: "qq" },
  { id: "c", role: "user", content: "q", paragraph_id: "", quote: "" },
  { id: "c", role: "user", content: "q", paragraph_id: 4, quote: 4 },
  { id: "c", role: "user", content: "q", created_at: 9 },
  null,
  3,
  "x",
  [],
  { id: "c", role: "user", content: "q", extra: 1 },
];
const overrideCases: unknown[] = [
  { a: { source_key: "k", src_text: "s", translation: "t" } },
  { a: { source_key: "k", translation: "" } },
  { a: { source_key: "", translation: "t" } },
  { a: { source_key: "k" } },
  { a: { source_key: 3, translation: "t" } },
  { a: null },
  { a: "x" },
  { a: [] },
  { "": { source_key: "k", translation: "t" } },
  { a: { source_key: "k", src_text: 4, translation: "t" } },
  { a: { source_key: "k", translation: 4 } },
  ["x", { source_key: "k", translation: "t" }],
  { a: { source_key: "k", translation: "t" }, b: { source_key: "k2", translation: "t2", src_text: "s2" } },
];
const termCases: unknown[] = [
  [{ source: "a", target: "b" }],
  [{ source: " a ", target: " b " }],
  [{ source: "", target: "b" }],
  [{ source: "a", target: "  " }],
  [{ source: "a" }],
  [{ source: 1, target: "b" }],
  [null, 4, "x", []],
  "x",
  null,
  {},
  [{ source: " a ", target: "b" }],
];
const settingsCases: Record<string, unknown>[] = [
  {},
  { model: "m" },
  { model: 5 },
  { model: null },
  { envFile: null },
  { envFile: "/x" },
  { envFile: 5 },
  { corePath: "" },
  { pages: "1-2", noReview: true },
  { noReview: "true" },
  { ignoreCache: false },
  { ignoreCache: 0 },
  { unknown: 1, model: "x" },
  { model: "" },
];

const generatedIds = (list: { id: string }[]) =>
  list.map((e) => ({ ...e, id: /^c[0-9a-z]+$/.test(e.id) && !["c1", "c"].includes(e.id) ? "GENERATED" : e.id }));

describe("sanitize bằng zod giữ nguyên hành vi của code cũ", () => {
  it("notes: từng ca và cả danh sách (khử trùng id)", () => {
    expect(roots.map((r) => sanitizeNotes(r))).toMatchSnapshot("gốc sai dạng");
    expect(highlightCases.map((c) => sanitizeNotes({ highlights: [c] }))).toMatchSnapshot("từng highlight");
    expect(sanitizeNotes({ highlights: highlightCases })).toMatchSnapshot("cả danh sách");
  });

  it("notes: hộp sai bị bỏ nhưng highlight được giữ, tối đa MAX_RECTS hộp, tọa độ kẹp về 0..1", () => {
    const [h] = sanitizeNotes({
      highlights: [hl({ rects: [[0, 0, NaN, 1], [-1, 2, 0.5, 5], ...Array.from({ length: MAX_RECTS + 20 }, () => [0, 0, 1, 1])] })],
    });
    expect(h.rects).toHaveLength(MAX_RECTS);
    expect(h.rects[0]).toEqual([0, 1, 0.5, 1]);
  });

  it("chat: tin hợp lệ, id sinh mới khi thiếu, giữ MAX_KEPT tin cuối", () => {
    expect(generatedIds(chatCases.flatMap((c) => sanitizeChat({ messages: [c] })))).toMatchSnapshot("từng tin");
    expect(generatedIds(sanitizeChat({ messages: chatCases }))).toMatchSnapshot("cả danh sách");
    const many = Array.from({ length: MAX_KEPT + 5 }, (_, i) => ({ id: `m${i}`, role: "user", content: String(i) }));
    const kept = sanitizeChat({ messages: many });
    expect(kept).toHaveLength(MAX_KEPT);
    expect(kept[0].id).toBe("m5");
  });

  it("overrides: record theo mã đoạn", () => {
    expect(roots.map((r) => sanitizeOverrides(r))).toMatchSnapshot("gốc sai dạng");
    expect(overrideCases.map((c) => sanitizeOverrides({ items: c }))).toMatchSnapshot("từng ca");
  });

  it("thuật ngữ người dùng", () => {
    expect(termCases.map((c) => sanitizeUserTerms(c))).toMatchSnapshot();
  });

  it("settings", () => {
    expect(settingsCases.map((c) => sanitizeSettings(c))).toMatchSnapshot();
  });

  it("không bao giờ ném lỗi với dữ liệu JSON bất kỳ", () => {
    const evil = [
      null,
      undefined,
      1,
      "x",
      [],
      {},
      { highlights: [null, [], { id: {} }, { id: "a", rects: [[[]]] }] },
      { messages: [Object.create(null), { role: {}, content: [] }] },
      { items: { a: { source_key: {} } } },
      Object.create(null),
    ];
    for (const r of evil) {
      expect(() => sanitizeNotes(r)).not.toThrow();
      expect(() => sanitizeChat(r)).not.toThrow();
      expect(() => sanitizeOverrides(r)).not.toThrow();
      expect(() => sanitizeUserTerms(r)).not.toThrow();
    }
    expect(() => sanitizeSettings({ model: {}, noReview: [], envFile: 3 })).not.toThrow();
  });
});
