import { describe, expect, it, vi } from "vitest";
import guard from "../../../../packages/contracts/fixtures/override-guard-cases.json";
import pendingCases from "../../../../packages/contracts/fixtures/pending-changes-cases.json";
import fixture from "../pdf/fixtures/bert-paragraphs.json";
import { ParagraphMap, parseParagraphMap } from "../pdf/parmap";
import { settle } from "../test/fake-assist";
import type { OverridesFile, ParagraphRecord, UserTerm } from "../translate/sidecar";
import {
  changedTerms,
  editProblem,
  mergeGlossary,
  normTerm,
  type OverrideEntry,
  OverridesStore,
  overrideProblem,
  overridesFile,
  pendingChanges,
  pyStrip,
  REASON_EMPTY,
  REASON_NUMBERS,
  REASON_TOKENS,
  rejectedOverrides,
  removeTerm,
  sanitizeOverrides,
  setTerm,
  tokenDiff,
  UserGlossaryStore,
} from "./edits";

const map = new ParagraphMap(parseParagraphMap(fixture)!);
const para = (over: Partial<ParagraphRecord> = {}): ParagraphRecord => ({
  id: "p1-01-aaaaaa",
  page: 1,
  kind: "body",
  src_box: [0.1, 0.1, 0.9, 0.2],
  dst_boxes: [[0.1, 0.1, 0.9, 0.2]],
  src_text: "Value is 3.5 here",
  dst_text: "Giá trị là 3,5 đây",
  source_key: "k1",
  src_raw: "{v1}Value is 3.5 <style id='2'>here</style>",
  dst_raw: "{v1}Giá trị là 3,5 <style id='2'>đây</style>",
  ...over,
});
const mapOf = (paragraphs: ParagraphRecord[]) => new ParagraphMap({ version: 1, source_pdf: "a.pdf", run_started_at: "t", paragraphs });
const term = (source: string, target: string): UserTerm => ({ source, target });

describe("chốt chặn bản sửa: đối chiếu với override_problem của Python", () => {
  it(`trả đúng như lõi trên ${guard.cases.length} ca sinh bằng apps/desktop/scripts/gen-override-guard-cases.py`, () => {
    expect(guard.cases.length).toBeGreaterThan(50);
    for (const c of guard.cases) {
      expect(overrideProblem(c.source, c.text), `${c.what} (thô)`).toBe(c.raw);
      expect(overrideProblem(c.source, pyStrip(c.text)), `${c.what} (đã strip)`).toBe(c.stripped);
      expect(pyStrip(c.text), `${c.what}: strip như Python`).toBe(c.strip);
      if (c.source !== null) expect(editProblem(c.source, c.text), `${c.what}: editProblem kiểm sau khi strip`).toBe(c.stripped);
    }
  });

  it("dùng đúng chữ lý do của lõi", () => {
    expect(overrideProblem("a", " ")).toBe(REASON_EMPTY);
    expect(overrideProblem("{v1}", "x")).toBe(REASON_TOKENS);
    expect(overrideProblem("1", "2")).toBe(REASON_NUMBERS);
    // placeholders are checked before digits
    expect(overrideProblem("{v1} 1", "2")).toBe(REASON_TOKENS);
  });

  it("chạy lại nhiều lần cho cùng kết quả (regex toàn cục không giữ trạng thái)", () => {
    for (let i = 0; i < 3; i++) expect(overrideProblem("{v1} 3.5", "{v1} 3,5")).toBeNull();
  });

  it("chỉ ra placeholder còn thiếu và thừa, đếm cả số lần", () => {
    expect(tokenDiff("{v1} a {v2} <style id='2'>b</style>", "{v2} a </style> {v3}")).toEqual({
      missing: ["{v1}", "<style id='2'>"],
      extra: ["{v3}"],
    });
    expect(tokenDiff("{v1}{v1}", "{v1}")).toEqual({ missing: ["{v1}"], extra: [] });
    expect(tokenDiff("x", "x")).toEqual({ missing: [], extra: [] });
  });
});

describe("thuật ngữ", () => {
  const base = [
    { source: "self-attention", target: "tự chú ý" },
    { source: "Encoder", target: "bộ mã hóa" },
    { source: " ", target: "bỏ" },
    { source: "decoder", target: "" },
  ];

  it("chuẩn hóa như glossary.norm của lõi", () => {
    expect(normTerm("  Self   Attention\t")).toBe("self attention");
    expect(normTerm("ENCODER")).toBe(normTerm("encoder"));
  });

  it("bảng gộp: dòng người dùng đè lên lượt 0 giữ vị trí, thuật ngữ mới ở cuối, bỏ dòng rỗng", () => {
    const rows = mergeGlossary(base, [term("ENCODER", "khối mã hóa"), term("token", "từ tố")]);
    expect(rows).toEqual([
      { source: "self-attention", target: "tự chú ý", base: "tự chú ý", edited: false },
      { source: "ENCODER", target: "khối mã hóa", base: "bộ mã hóa", edited: true },
      { source: "token", target: "từ tố", base: null, edited: true },
    ]);
  });

  it("sửa bản dịch: thêm dòng, thay dòng cũ tại chỗ, trùng lượt 0 thì bỏ dòng, rỗng thì không đổi", () => {
    let user = setTerm([], base, "encoder", "khối mã hóa")!;
    expect(user).toEqual([term("Encoder", "khối mã hóa")]);
    user = setTerm([...user, term("token", "từ tố")], base, "Encoder ", " khối mã hóa 2 ")!;
    expect(user).toEqual([term("Encoder", "khối mã hóa 2"), term("token", "từ tố")]);
    expect(setTerm(user, base, "ENCODER", "bộ mã hóa")).toEqual([term("token", "từ tố")]);
    expect(setTerm(user, base, "encoder", "   ")).toBeNull();
    expect(setTerm(user, base, "", "x")).toBeNull();
    expect(setTerm([], base, "self-attention", "tự chú ý")).toEqual([]);
    expect(setTerm([], base, "Mới", "thuật ngữ mới")).toEqual([term("Mới", "thuật ngữ mới")]);
  });

  it("bỏ dòng người dùng: không phân biệt hoa thường", () => {
    expect(removeTerm([term("Encoder", "x"), term("t", "y")], "encoder")).toEqual([term("t", "y")]);
  });

  it("thuật ngữ đã đổi so với lần chạy gần nhất, như edits.changed_terms", () => {
    expect(changedTerms([term("a", "1"), term("B", "2")], [term("a", "1"), term("b", "3"), term("c", "4")])).toEqual(["B", "c"]);
    expect(changedTerms([term("a", "1")], null)).toEqual(["a"]);
    expect(changedTerms([], [])).toEqual([]);
    expect(changedTerms([term("A  b", "1")], [term("a b", "1")])).toEqual([]);
  });
});

describe("thay đổi chưa dựng lại", () => {
  const p = para();
  const m = mapOf([p, para({ id: "p1-02-bbbbbb", source_key: "k2", src_raw: "Hello", dst_raw: "Xin chào" })]);
  const memory = { k1: p.dst_raw, k2: "Xin chào" };
  const edit = (translation: string, over: Partial<OverrideEntry> = {}): OverrideEntry => ({
    id: p.id,
    source_key: "k1",
    src_text: "",
    translation,
    ...over,
  });

  it("không có gì đổi thì 0", () => {
    expect(pendingChanges(m, [], [], { applied: [], memory })).toEqual({ edited: [], restored: [], terms: [], total: 0 });
  });

  it("bản sửa chưa có trong PDF được tính; đã áp (dst_raw trùng, kể cả khác khoảng trắng hai đầu) thì không", () => {
    const e = edit("{v1}Đã sửa 3.5 <style id='2'>đây</style>");
    expect(pendingChanges(m, [e], [], { applied: [], memory }).edited).toEqual([p.id]);
    const applied = mapOf([{ ...p, dst_raw: e.translation }]);
    expect(pendingChanges(applied, [{ ...e, translation: `  ${e.translation}\n` }], [], { applied: [], memory }).total).toBe(0);
  });

  it("bản sửa bị chốt chặn chặn hay không còn đoạn nào có source_key đó thì không tính", () => {
    expect(pendingChanges(m, [edit("mất placeholder")], [], { applied: [], memory }).total).toBe(0);
    expect(pendingChanges(m, [edit("x", { source_key: "khong-co" })], [], { applied: [], memory }).total).toBe(0);
    expect(pendingChanges(null, [edit("{v1}x 3.5 <style id='2'>y</style>")], [], null).total).toBe(0);
  });

  it("đoạn vừa khôi phục (bỏ bản sửa mà PDF còn chữ sửa) được tính nhờ bộ nhớ dịch", () => {
    const shown = mapOf([{ ...p, dst_raw: "{v1}Chữ sửa 3.5 <style id='2'>x</style>" }]);
    expect(pendingChanges(shown, [], [], { applied: [], memory }).restored).toEqual([p.id]);
    // no memory (old translation): unknown, not counted
    expect(pendingChanges(shown, [], [], { applied: [], memory: null }).total).toBe(0);
    // a paragraph that still has an edit is "sửa" (edited), not "khôi phục" (restored)
    expect(pendingChanges(shown, [edit("{v1}Chữ sửa 3.5 <style id='2'>x</style>")], [], { applied: [], memory }).total).toBe(0);
  });

  it("thuật ngữ so với glossary-user.applied.json; chưa có mốc thì không tính", () => {
    const r = pendingChanges(m, [], [term("encoder", "khối mã hóa")], { applied: [], memory });
    expect(r).toMatchObject({ terms: ["encoder"], total: 1 });
    expect(pendingChanges(m, [], [], { applied: [term("encoder", "x")], memory }).terms).toEqual(["encoder"]);
    expect(pendingChanges(m, [], [term("a", "b")], null).total).toBe(0);
    const all = pendingChanges(m, [edit("{v1}Đã sửa 3,5 <style id='2'>đây</style>")], [term("encoder", "khối")], { applied: null, memory });
    expect(all.total).toBe(2);
  });

  it("trên bản đồ BERT thật: sửa một đoạn rồi khôi phục", () => {
    const target = map.file.paragraphs.find((r) => r.kind === "body" && r.dst_raw.startsWith("[VI]"))!;
    const mem = Object.fromEntries(map.file.paragraphs.map((r) => [r.source_key, r.dst_raw]));
    const e: OverrideEntry = {
      id: target.id,
      source_key: target.source_key,
      src_text: target.src_text,
      translation: target.dst_raw.replace("[VI]", "[SỬA]"),
    };
    expect(pendingChanges(map, [e], [], { applied: [], memory: mem }).total).toBe(1);
    expect(pendingChanges(map, [], [], { applied: [], memory: mem }).total).toBe(0);
  });

  it("lý do bị từ chối chỉ còn cho bản sửa vẫn còn trong overrides.json", () => {
    const r = rejectedOverrides(
      [
        { id: p.id, reason: REASON_TOKENS },
        { id: "khac", reason: "x" },
      ],
      [edit("x")],
    );
    expect([...r]).toEqual([[p.id, REASON_TOKENS]]);
    expect(rejectedOverrides(undefined, []).size).toBe(0);
  });
});

describe("OverridesStore", () => {
  const io = (initial: OverridesFile = { version: 1, items: {} }) => {
    const saved: OverridesFile[] = [];
    let release: (() => void) | null = null;
    return {
      saved,
      hold() {
        return new Promise<void>((r) => (release = r));
      },
      release: () => release?.(),
      load: vi.fn(async () => initial),
      save: vi.fn(async (_dir: string, f: OverridesFile) => {
        saved.push(structuredClone(f));
      }),
    };
  };

  it("đọc file, bỏ mục sai dạng", () => {
    expect(
      sanitizeOverrides({
        version: 1,
        items: {
          a: { source_key: "k", src_text: "s", translation: "t" },
          b: { source_key: "", translation: "x" },
          c: { source_key: 5 },
          "": { source_key: "k", translation: "t" },
        },
      }),
    ).toEqual([{ id: "a", source_key: "k", src_text: "s", translation: "t" }]);
    expect(sanitizeOverrides(null)).toEqual([]);
    expect(overridesFile([{ id: "a", source_key: "k", src_text: "s", translation: "t" }])).toEqual({
      version: 1,
      items: { a: { source_key: "k", src_text: "s", translation: "t" } },
    });
  });

  it("lưu bản sửa hợp lệ, từ chối bản mất placeholder hay đổi số mà không ghi, khôi phục thì bỏ mục", async () => {
    const f = io();
    const s = new OverridesStore("/a-vi", () => undefined, f);
    await s.load();
    const p = para();
    expect(s.save(p, "Giá trị 3,5 đây")).toBe(REASON_TOKENS);
    expect(s.save(p, "{v1}Giá trị 4 <style id='2'>đây</style>")).toBe(REASON_NUMBERS);
    expect(s.save(p, "  ")).toBe(REASON_EMPTY);
    await settle();
    expect(f.save).not.toHaveBeenCalled();
    expect(s.save(p, "{v1}Giá trị 3,5 <style id='2'>đây</style>")).toBeNull();
    await s.flush();
    expect(f.saved.slice(-1)[0]!.items[p.id]).toEqual({
      source_key: "k1",
      src_text: p.src_text,
      translation: "{v1}Giá trị 3,5 <style id='2'>đây</style>",
    });
    // saving exactly the same text again: no extra write
    expect(s.save(p, "{v1}Giá trị 3,5 <style id='2'>đây</style>")).toBeNull();
    await s.flush();
    expect(f.save).toHaveBeenCalledTimes(1);
    expect(s.get(p.id)?.translation).toContain("3,5");
    expect(s.restore(p.id)).toBe(true);
    await s.flush();
    expect(f.saved.slice(-1)[0]!.items).toEqual({});
    expect(s.get(p.id)).toBeNull();
  });

  it("đoạn không có source_key (bản đồ cũ) không sửa được", async () => {
    const s = new OverridesStore("/a-vi", () => undefined, io());
    await s.load();
    expect(s.save(para({ source_key: "" }), "x")).toContain("dịch lại");
  });

  it("nhiều lần lưu nhanh liên tiếp: ghi tuần tự, bản cuối không mất", async () => {
    const f = io();
    let n = 0;
    f.save.mockImplementation(async (_d, file) => {
      n++;
      await new Promise((r) => setTimeout(r, 5));
      f.saved.push(structuredClone(file));
    });
    const s = new OverridesStore("/a-vi", () => undefined, f);
    await s.load();
    for (let i = 0; i < 20; i++) s.save(para({ id: `p1-${i}`, source_key: `k${i}` }), "{v1}x 3.5 <style id='2'>y</style>");
    await s.flush();
    expect(n).toBeLessThanOrEqual(3);
    expect(Object.keys(f.saved.slice(-1)[0]!.items)).toHaveLength(20);
  });

  it("file hỏng: không ghi đè, báo lỗi", async () => {
    const errors: string[] = [];
    const s = new OverridesStore("/a-vi", (m) => errors.push(m), {
      load: async () => Promise.reject("overrides.json hỏng"),
      save: vi.fn(),
    });
    await s.load();
    expect(s.getSnapshot().status).toBe("broken");
    expect(s.save(para(), "{v1}x 3.5 <style id='2'>y</style>")).toContain("hỏng");
    expect(errors.length).toBeGreaterThan(0);
  });

  it("sửa trước khi nạp xong được giữ và ghi sau khi nạp", async () => {
    const f = io({ version: 1, items: { cu: { source_key: "kc", src_text: "", translation: "cũ" } } });
    const s = new OverridesStore("/a-vi", () => undefined, f);
    const loading = s.load();
    expect(s.save(para(), "{v1}x 3.5 <style id='2'>y</style>")).toBeNull();
    await loading;
    await s.flush();
    expect(Object.keys(f.saved.slice(-1)[0]!.items).sort()).toEqual(["cu", para().id]);
  });
});

describe("UserGlossaryStore", () => {
  const base = [{ source: "encoder", target: "bộ mã hóa" }];

  it("sửa, quay về lượt 0, thêm, bỏ; chỉ ghi khi có đổi", async () => {
    const saved: UserTerm[][] = [];
    const s = new UserGlossaryStore("/a-vi", () => undefined, {
      load: async () => [term("token", "từ tố")],
      save: async (_d, t) => void saved.push([...t]),
    });
    await s.load();
    expect(s.setTarget(base, "Encoder", "khối mã hóa")).toBe(true);
    await s.flush();
    expect(saved.slice(-1)[0]).toEqual([term("token", "từ tố"), term("encoder", "khối mã hóa")]);
    expect(s.setTarget(base, "encoder", "  ")).toBe(false);
    expect(s.setTarget(base, "encoder", "bộ mã hóa")).toBe(true);
    await s.flush();
    expect(saved.slice(-1)[0]).toEqual([term("token", "từ tố")]);
    const writes = saved.length;
    expect(s.setTarget(base, "encoder", "bộ mã hóa")).toBe(true);
    await s.flush();
    expect(saved.length).toBe(writes);
    expect(s.remove("TOKEN")).toBe(true);
    await s.flush();
    expect(saved.slice(-1)[0]).toEqual([]);
  });
});

describe("pendingChanges: bộ ca dùng chung với lõi (packages/core/tests/test_rebuild.py, edits.pending_keys)", () => {
  const records = pendingCases.records;
  it.each(pendingCases.cases)("$name", (c) => {
    const paragraphs = records.map((r) => ({
      ...para(),
      ...r,
      kind: "body" as const,
      dst_raw: (c as { records_override?: Record<string, string> }).records_override?.[r.id] ?? r.dst_raw,
      src_text: r.src_raw,
      dst_text: r.dst_raw,
    }));
    const file = { version: 1 as const, source_pdf: "x.pdf", run_started_at: "t", paragraphs };
    const pmap = new ParagraphMap(file);
    const overrides: OverrideEntry[] = Object.entries(c.overrides).map(([id, o]) => ({
      id,
      source_key: o.source_key,
      src_text: "",
      translation: o.translation,
    }));
    const user: UserTerm[] = c.user_terms.map(([source, target]) => ({ source, target }));
    const applied: UserTerm[] = c.applied_terms.map(([source, target]) => ({ source, target }));
    const got = pendingChanges(pmap, overrides, user, { applied, memory: pendingCases.memory });
    const keyOf = (id: string) => paragraphs.find((p) => p.id === id)!.source_key;
    const expected = c.expected;
    expect(got.edited.map((oid) => overrides.find((o) => o.id === oid)!.source_key).sort()).toEqual([...expected.edited_keys].sort());
    expect(got.restored.map(keyOf).sort()).toEqual([...expected.restored_keys].sort());
    expect([...got.terms].sort()).toEqual([...expected.terms].sort());
    // the affected pages, computed as the core does: edited paragraphs, restored paragraphs and paragraphs containing a changed term, plus every paragraph with the same source_key
    const keys = new Set([...got.edited.map((oid) => overrides.find((o) => o.id === oid)!.source_key), ...got.restored.map(keyOf)]);
    const lowered = got.terms.map((t) => t.toLowerCase());
    for (const p of paragraphs) if (lowered.some((t) => p.src_raw.toLowerCase().includes(t))) keys.add(p.source_key);
    expect([...new Set(paragraphs.filter((p) => keys.has(p.source_key)).map((p) => p.page))].sort()).toEqual([...expected.pages].sort());
  });
});
