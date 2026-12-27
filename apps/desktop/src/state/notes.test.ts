import { describe, expect, it, vi } from "vitest";
import fixture from "../pdf/fixtures/bert-paragraphs.json";
import { ParagraphMap, parseParagraphMap, rotateBox } from "../pdf/parmap";
import type { PageText, Span } from "../pdf/text-locate";
import { settle } from "../test/fake-assist";
import type { Box, Highlight, NotesFile, ParagraphMapFile, ParagraphRecord } from "../translate/sidecar";
import {
  highlightOfWords,
  highlightsFromSelection,
  MAX_RECTS,
  type NotesIO,
  NotesStore,
  paragraphHighlight,
  rebindHighlights,
  rebindOne,
  sameSpot,
  sanitizeNotes,
  sortHighlights,
} from "./notes";
import { jsonBytes, MAX_SAVE_BYTES } from "./sidecar-list";
import { WriteQueue } from "./write-queue";

/** Fake disk: stored per folder; each write can be slow or fail. */
function memoryIO(initial: Record<string, NotesFile> = {}) {
  const files = { ...initial };
  const writes: { dir: string; count: number }[] = [];
  let delay = 0;
  let failWith: string | null = null;
  let loadError: string | null = null;
  const io: NotesIO = {
    load: async (dir) => {
      if (loadError) throw new Error(loadError);
      return files[dir] ?? { version: 2, highlights: [] };
    },
    save: async (dir, notes) => {
      if (delay) await new Promise((r) => setTimeout(r, delay));
      if (failWith) throw new Error(failWith);
      files[dir] = JSON.parse(JSON.stringify(notes));
      writes.push({ dir, count: notes.highlights.length });
    },
  };
  return {
    io,
    files,
    writes,
    setDelay: (ms: number) => (delay = ms),
    failSaves: (m: string | null) => (failWith = m),
    failLoad: (m: string | null) => (loadError = m),
  };
}

const base = {
  paragraph_id: "p1-03-d79da3",
  side: "src" as const,
  page: 1,
  color: "yellow" as const,
  rects: [[0.27, 0.27, 0.34, 0.277]] as Box[],
  text: "Abstract",
  offset: 0,
};

describe("WriteQueue", () => {
  it("writes one at a time and coalesces bursts into one more write with the latest state", async () => {
    let value = 0;
    const seen: number[] = [];
    let inFlight = 0;
    let maxInFlight = 0;
    const q = new WriteQueue<number>(
      async (v) => {
        inFlight++;
        maxInFlight = Math.max(maxInFlight, inFlight);
        await new Promise((r) => setTimeout(r, 5));
        seen.push(v);
        inFlight--;
      },
      () => value,
      () => undefined,
    );
    value = 1;
    void q.request();
    for (let i = 2; i <= 10; i++) {
      value = i;
      void q.request();
    }
    await q.flush();
    expect(maxInFlight).toBe(1);
    expect(seen).toEqual([1, 10]);
  });

  it("reports an error and writes everything again on the next change", async () => {
    let fail = true;
    const errors: unknown[] = [];
    const seen: string[] = [];
    let value = "a";
    const q = new WriteQueue<string>(
      async (v) => {
        if (fail) throw new Error("disk full");
        seen.push(v);
      },
      () => value,
      (e) => errors.push(e),
      [], // no retries: this test checks error reporting and rewriting on the next change
    );
    await q.request();
    expect(errors).toHaveLength(1);
    expect(q.hasError).toBe(true);
    fail = false;
    value = "b";
    await q.request();
    expect(seen).toEqual(["b"]);
    expect(q.hasError).toBe(false);
  });

  it("retries a transient failure with backoff, writing the latest state, before reporting", async () => {
    let failures = 2;
    const errors: unknown[] = [];
    const seen: string[] = [];
    const attempts: number[] = [];
    let value = "a";
    const q = new WriteQueue<string>(
      async (v) => {
        attempts.push(Date.now());
        if (failures-- > 0) throw new Error("ổ ngoài đang ngủ");
        seen.push(v);
      },
      () => value,
      (e) => errors.push(e),
      [30, 60, 90],
    );
    const done = q.request();
    value = "b"; // a change arriving while waiting to retry: the next attempt writes this version
    await done;
    expect(errors).toEqual([]);
    expect(seen).toEqual(["b"]);
    expect(q.hasError).toBe(false);
    expect(attempts).toHaveLength(3);
    expect(attempts[1] - attempts[0]).toBeGreaterThanOrEqual(25);
    expect(attempts[2] - attempts[1]).toBeGreaterThanOrEqual(55);
  });

  it("reports once after the last retry fails", async () => {
    let calls = 0;
    const errors: unknown[] = [];
    const q = new WriteQueue<number>(
      async () => {
        calls++;
        throw new Error("Permission denied");
      },
      () => 1,
      (e) => errors.push(e),
      [1, 1, 1],
    );
    await q.request();
    expect(calls).toBe(4);
    expect(errors).toHaveLength(1);
    expect(q.hasError).toBe(true);
  });
});

describe("sanitizeNotes", () => {
  it("keeps valid highlights and drops broken ones", () => {
    const list = sanitizeNotes({
      version: 2,
      highlights: [
        { ...base, id: "a", created_at: "2026-11-21T00:00:00Z", note: "n", rects: [[-1, 0.2, 2, 0.3], "x"] },
        { ...base, id: "a" }, // duplicate
        { ...base, id: "b", side: "both" },
        { ...base, id: "c", page: 0 },
        { ...base, id: "d", offset: "x", needs_review: "yes" },
        { ...base, id: "e", color: "purple" }, // color outside the four colors
        { ...base, id: "f", color: undefined }, // missing color
        { ...base, id: "g", color: "green" },
      ],
    });
    expect(list.map((h) => h.id)).toEqual(["a", "d", "g"]);
    expect(list.map((h) => h.color)).toEqual(["yellow", "yellow", "green"]);
    expect(list[0].rects).toEqual([[0, 0.2, 1, 0.3]]);
    expect(list[1].offset).toBe(-1);
    expect(list[1].needs_review).toBeUndefined();
    expect(sanitizeNotes(null)).toEqual([]);
  });

  it("sorts by page, then from top to bottom", () => {
    const mk = (id: string, page: number, top: number): Highlight => ({
      ...base,
      id,
      page,
      rects: [[0, top, 1, top + 0.01]],
      created_at: "",
    });
    expect(sortHighlights([mk("c", 2, 0.1), mk("b", 1, 0.5), mk("a", 1, 0.2)]).map((h) => h.id)).toEqual(["a", "b", "c"]);
  });
});

describe("NotesStore", () => {
  it("loads, adds, edits and deletes, writing each change", async () => {
    const disk = memoryIO();
    const store = new NotesStore("/d", () => undefined, disk.io);
    await store.load();
    const h = store.add({ ...base, text: "  Abstract \n" })!;
    expect(h.text).toBe("Abstract");
    store.setNote(h.id, "  quan trọng  ");
    await store.flush();
    expect(disk.files["/d"].highlights[0].note).toBe("quan trọng");
    store.setNote(h.id, "");
    await store.flush();
    expect(disk.files["/d"].highlights[0].note).toBeUndefined();
    store.remove(h.id);
    await store.flush();
    expect(disk.files["/d"].highlights).toEqual([]);
  });

  it("đổi màu lưu đúng color; Hoàn tác đặt lại đúng highlight ở chỗ cũ, không đè khi mã đã có lại", async () => {
    const disk = memoryIO();
    const store = new NotesStore("/d", () => undefined, disk.io);
    await store.load();
    const a = store.add(base)!;
    const b = store.add({ ...base, text: "BERT", offset: 4 })!;
    expect(store.setColor(a.id, "red")).toBe(true);
    await store.flush();
    expect(disk.files["/d"].highlights.find((h) => h.id === a.id)?.color).toBe("red");
    expect(store.setColor("khong-co", "blue")).toBe(false);
    const removed = store.items.find((h) => h.id === a.id)!;
    store.remove(a.id);
    expect(store.reinstate(removed, 0)).toBe(true);
    await store.flush();
    expect(disk.files["/d"].highlights.map((h) => h.id)).toEqual([a.id, b.id]);
    expect(disk.files["/d"].highlights[0]).toEqual(removed);
    expect(store.reinstate(removed, 0)).toBe(false);
    expect(store.items).toHaveLength(2);
  });

  it("does not duplicate the same spot (overlapping highlight clicks)", async () => {
    const disk = memoryIO();
    const store = new NotesStore("/d", () => undefined, disk.io);
    await store.load();
    const a = store.add(base)!;
    const b = store.add(base)!;
    expect(b.id).toBe(a.id);
    // same place but with a new note: attached to the existing one
    const c = store.add({ ...base, note: "giải thích" })!;
    expect(c.id).toBe(a.id);
    expect(store.items).toHaveLength(1);
    expect(store.items[0].note).toBe("giải thích");
    // partial overlap (different text) is a different highlight
    store.add({ ...base, text: "Abs", rects: [[0.27, 0.27, 0.3, 0.277]] });
    expect(store.items).toHaveLength(2);
  });

  it("keeps edits made before the file finished loading", async () => {
    const disk = memoryIO({ "/d": { version: 2, highlights: [{ ...base, id: "old", created_at: "2026-01-01" }] } });
    disk.setDelay(0);
    const store = new NotesStore("/d", () => undefined, disk.io);
    const loading = store.load();
    store.add({ ...base, text: "BERT", offset: 0, paragraph_id: "p1-01-255ef4" });
    await loading;
    await store.flush();
    expect(disk.files["/d"].highlights.map((h) => h.text)).toEqual(["Abstract", "BERT"]);
  });

  it("refuses a change that would push notes.json past the size Rust accepts, but still allows deleting", async () => {
    const big = "ữ".repeat(20000); // 60 KB of UTF-8, exactly the MAX_NOTE limit
    const highlights: Highlight[] = Array.from({ length: 118 }, (_, i) => ({
      ...base,
      id: `h${i}`,
      page: i + 1,
      note: big,
      created_at: "t",
    }));
    const disk = memoryIO({ "/d": { version: 2, highlights } });
    const errors: string[] = [];
    const store = new NotesStore("/d", (m) => errors.push(m), disk.io);
    await store.load();
    expect(jsonBytes(store.items)).toBeLessThan(MAX_SAVE_BYTES);
    let added = 0;
    while (store.add({ ...base, page: 1000 + added, note: big })) added++;
    expect(added).toBeGreaterThan(0);
    expect(added).toBeLessThan(10);
    expect(jsonBytes(store.items)).toBeLessThanOrEqual(MAX_SAVE_BYTES);
    expect(errors[errors.length - 1]).toContain("8 MB");
    await store.flush();
    expect(disk.files["/d"].highlights).toHaveLength(118 + added);
    // Deleting (shrinking) is always accepted; adding again works afterwards.
    store.remove("h0");
    expect(store.items).toHaveLength(117 + added);
    expect(store.add({ ...base, page: 5000, note: "ngắn" })).not.toBeNull();
  });

  it("never overwrites a notes file it could not read", async () => {
    const disk = memoryIO();
    disk.failLoad("JSON hỏng");
    const errors: string[] = [];
    const store = new NotesStore("/d", (m) => errors.push(m), disk.io);
    await store.load();
    expect(store.getSnapshot().status).toBe("broken");
    expect(store.add(base)).toBeNull();
    await settle();
    expect(disk.writes).toEqual([]);
    expect(errors[0]).toContain("JSON hỏng");
  });

  it("reports failed writes through the notice callback and retries on the next change", async () => {
    const disk = memoryIO();
    const errors: string[] = [];
    const store = new NotesStore("/d", (m) => errors.push(m), disk.io);
    await store.load();
    disk.failSaves("Permission denied");
    vi.useFakeTimers();
    try {
      store.add(base);
      const done = store.flush();
      await vi.runAllTimersAsync(); // the retries are spaced out
      await done;
    } finally {
      vi.useRealTimers();
    }
    expect(errors.filter((e) => e.includes("Không lưu được ghi chú") && e.includes("Permission denied"))).toHaveLength(1);
    disk.failSaves(null);
    store.add({ ...base, text: "BERT", paragraph_id: "p1-01-255ef4" });
    await store.flush();
    expect(disk.files["/d"].highlights).toHaveLength(2); // the failed version is written again too
  });

  it("loses nothing under rapid changes and writes far fewer times than changes", async () => {
    const disk = memoryIO();
    disk.setDelay(3);
    const store = new NotesStore("/d", () => undefined, disk.io);
    await store.load();
    for (let i = 0; i < 30; i++) store.add({ ...base, text: `t${i}`, offset: i });
    await store.flush();
    expect(disk.files["/d"].highlights).toHaveLength(30);
    expect(disk.writes.length).toBeLessThanOrEqual(3);
  });

  it("after the document is closed, finishes pending writes into its own folder and accepts nothing else", async () => {
    const disk = memoryIO();
    disk.setDelay(5);
    const a = new NotesStore("/a", () => undefined, disk.io);
    await a.load();
    a.add(base);
    a.dispose();
    expect(a.add({ ...base, text: "late" })).toBeNull();
    const b = new NotesStore("/b", () => undefined, disk.io);
    await b.load();
    await a.flush();
    expect(disk.files["/a"].highlights.map((h) => h.text)).toEqual(["Abstract"]);
    expect(disk.files["/b"]).toBeUndefined();
  });

  it("caps rects and refuses empty highlights", async () => {
    const store = new NotesStore("/d", () => undefined, memoryIO().io);
    await store.load();
    const many = Array.from({ length: MAX_RECTS + 50 }, (_, i) => [0, i / 1000, 0.1, i / 1000 + 0.001] as Box);
    expect(store.add({ ...base, rects: many })!.rects).toHaveLength(MAX_RECTS);
    expect(store.add({ ...base, text: "   ", rects: [] })).toBeNull();
  });

  it("removing a highlight that is not there is a no-op", async () => {
    const disk = memoryIO();
    const store = new NotesStore("/d", () => undefined, disk.io);
    await store.load();
    store.remove("missing");
    await settle();
    expect(disk.writes).toEqual([]);
  });

  it("sameSpot compares rects when the offset is unknown", () => {
    const a = { ...base, offset: -1, paragraph_id: "" };
    expect(sameSpot(a, { ...a })).toBe(true);
    expect(sameSpot(a, { ...a, rects: [[0.5, 0.5, 0.6, 0.6]] })).toBe(false);
  });
});

// ---- rebinding ----

const rec = (id: string, dst: string, dstBoxes: Box[] = [[0.1, 0.1, 0.9, 0.2]], page = 1): ParagraphRecord => ({
  id,
  page,
  kind: "body",
  src_box: [0.1, 0.1, 0.9, 0.2],
  dst_boxes: dstBoxes,
  src_text: `src ${id}`,
  dst_text: dst,
  source_key: id,
  src_raw: "",
  dst_raw: "",
});
const mapOf = (...paragraphs: ParagraphRecord[]) =>
  new ParagraphMap({ version: 1, source_pdf: "x.pdf", run_started_at: String(Math.random()), paragraphs } as ParagraphMapFile);
/** Page text: one line per span, inside the paragraph box [0.1, 0.1, 0.9, 0.2]. */
const pageWith = (lines: string[], rotation: PageText["rotation"] = 0): PageText => ({
  rotation,
  spans: lines.map((text, i): Span => ({ text, box: rotateBox([0.1, 0.1 + i * 0.03, 0.9, 0.125 + i * 0.03], rotation) })),
});
const dstHl = (over: Partial<Highlight> = {}): Highlight => ({
  id: "h1",
  paragraph_id: "p",
  side: "dst",
  page: 1,
  color: "blue",
  rects: [[0.2, 0.1, 0.3, 0.125]],
  text: "mô hình",
  offset: 4,
  created_at: "2026-11-21",
  ...over,
});

describe("rebindOne", () => {
  it("keeps a highlight whose paragraph text did not change", () => {
    const old = mapOf(rec("p", "Một mô hình mới"));
    const cur = mapOf(rec("p", "Một mô hình mới"));
    expect(rebindOne(dstHl(), cur, null, old).changed).toBe(false);
  });

  it("keeps it without the old map when the text is still at the same offset", () => {
    expect(rebindOne(dstHl(), mapOf(rec("p", "Một mô hình mới")), null).changed).toBe(false);
  });

  it("moves the rects when the text moved inside the edited paragraph", () => {
    const old = mapOf(rec("p", "Một mô hình mới"));
    const cur = mapOf(rec("p", "Chúng tôi giới thiệu một mô hình mới"));
    const page = pageWith(["Chúng tôi giới thiệu", "một mô hình mới"]);
    const r = rebindOne(dstHl(), cur, page, old);
    expect(r.changed).toBe(true);
    expect(r.highlight.offset).toBe(25);
    expect(r.highlight.needs_review).toBeUndefined();
    expect(r.highlight.rects).toHaveLength(1);
    const [x0, y0, x1] = r.highlight.rects[0];
    expect(y0).toBeCloseTo(0.13); // second line
    expect(x0).toBeGreaterThan(0.1);
    expect(x1).toBeLessThan(0.9);
  });

  it("turns into a whole-paragraph highlight marked for review when the text is gone", () => {
    const old = mapOf(rec("p", "Một mô hình mới"));
    const cur = mapOf(
      rec("p", "Một kiến trúc mới", [
        [0.1, 0.1, 0.9, 0.2],
        [0.1, 0.3, 0.5, 0.35],
      ]),
    );
    const r = rebindOne(dstHl({ note: "giữ ghi chú" }), cur, pageWith(["Một kiến trúc mới"]), old);
    expect(r.highlight.needs_review).toBe(true);
    expect(r.highlight.rects).toEqual([
      [0.1, 0.1, 0.9, 0.2],
      [0.1, 0.3, 0.5, 0.35],
    ]);
    expect(r.highlight.note).toBe("giữ ghi chú");
  });

  it("uses the displayed frame for whole-paragraph boxes on rotated pages", () => {
    const cur = mapOf(rec("p", "khác hẳn"));
    const r = rebindOne(dstHl(), cur, pageWith(["khác hẳn"], 90), mapOf(rec("p", "Một mô hình mới")));
    expect(r.highlight.rects[0]).toEqual(rotateBox([0.1, 0.1, 0.9, 0.2], 90));
  });

  it("marks for review and keeps old rects when the paragraph disappeared", () => {
    const old = mapOf(rec("p", "Một mô hình mới"));
    const cur = mapOf(rec("q", "chuyện khác"));
    const r = rebindOne(dstHl(), cur, null, old);
    expect(r.highlight.needs_review).toBe(true);
    expect(r.highlight.rects).toEqual(dstHl().rects);
  });

  it("follows the text to a re-numbered paragraph on the same page", () => {
    const old = mapOf(rec("p", "Một mô hình mới"));
    const cur = mapOf(rec("p2", "Đây là một mô hình mới"));
    const r = rebindOne(dstHl(), cur, pageWith(["Đây là một mô hình mới"]), old);
    expect(r.highlight.paragraph_id).toBe("p2");
    expect(r.highlight.needs_review).toBeUndefined();
  });

  it("picks the occurrence nearest the old offset when the text appears several times", () => {
    const old = mapOf(rec("p", "mô hình A và mô hình B"));
    // the highlighted text is the second occurrence ("mô hình B", offset 13); the new version adds text at the start
    const cur = mapOf(rec("p", "Xét mô hình A và mô hình B"));
    const page = pageWith(["Xét mô hình A", "và mô hình B"]);
    const r = rebindOne(dstHl({ offset: 13 }), cur, page, old);
    expect(r.highlight.offset).toBe(17);
    expect(r.highlight.rects[0][1]).toBeCloseTo(0.13); // line of the second occurrence
    const first = rebindOne(dstHl({ offset: 0 }), cur, page, old);
    expect(first.highlight.offset).toBe(4);
    expect(first.highlight.rects[0][1]).toBeCloseTo(0.1);
  });

  it("clears needs_review once the text is found again", () => {
    const old = mapOf(rec("p", "x"));
    const cur = mapOf(rec("p", "lại có mô hình"));
    const r = rebindOne(dstHl({ needs_review: true, offset: -1 }), cur, pageWith(["lại có mô hình"]), old);
    expect(r.highlight.needs_review).toBeUndefined();
  });

  it("leaves source-side highlights alone while their paragraph exists", () => {
    const old = mapOf(rec("p", "a"));
    const cur = mapOf(rec("p", "b"));
    expect(rebindOne({ ...dstHl(), side: "src", text: "src p", offset: 0 }, cur, null, old).changed).toBe(false);
  });

  it("does not touch page-only highlights made before the map existed", () => {
    const h = dstHl({ paragraph_id: "", text: "không có", offset: -1 });
    expect(rebindOne(h, mapOf(rec("p", "chuyện khác")), null).changed).toBe(false);
  });

  it("is idempotent", () => {
    const old = mapOf(rec("p", "Một mô hình mới"));
    const cur = mapOf(rec("p", "Một kiến trúc mới"));
    const once = rebindOne(dstHl(), cur, pageWith(["Một kiến trúc mới"]), old).highlight;
    expect(rebindOne(once, cur, pageWith(["Một kiến trúc mới"])).changed).toBe(false);
  });
});

describe("rebindHighlights", () => {
  it("reads each page once and only for edited destination paragraphs", async () => {
    const old = mapOf(rec("p", "Một mô hình mới"), rec("q", "giữ nguyên", undefined, 2));
    const cur = mapOf(rec("p", "Nay là một mô hình mới"), rec("q", "giữ nguyên", undefined, 2));
    const pageText = vi.fn(async (_side: string, page: number) => (page === 1 ? pageWith(["Nay là một mô hình mới"]) : null));
    const list = [dstHl(), dstHl({ id: "h2", offset: 4 }), dstHl({ id: "h3", paragraph_id: "q", page: 2, text: "nguyên", offset: 4 })];
    const r = await rebindHighlights(list, cur, pageText, old);
    expect(r.changed).toBe(true);
    expect(pageText).toHaveBeenCalledTimes(1);
    expect(r.highlights[0].offset).toBe(11);
    expect(r.highlights[2]).toBe(list[2]);
    const again = await rebindHighlights(r.highlights, cur, pageText, old);
    expect(again.changed).toBe(false);
  });

  it("survives a page that cannot be read", async () => {
    const r = await rebindHighlights(
      [dstHl()],
      mapOf(rec("p", "Nay là một mô hình mới")),
      async () => {
        throw new Error("pdf đóng");
      },
      mapOf(rec("p", "Một mô hình mới")),
    );
    expect(r.highlights[0].needs_review).toBe(true);
  });
});

describe("highlightsFromSelection", () => {
  const map = new ParagraphMap(parseParagraphMap(fixture)!);

  it("binds to the paragraph and computes the offset", async () => {
    const list = await highlightsFromSelection(
      "src",
      [{ page: 1, rects: [[0.15, 0.3, 0.45, 0.31]], rotation: 0, text: "language representa-\ntion" }],
      map,
      async () => null,
      "red",
      "ghi chú",
    );
    expect(list).toHaveLength(1);
    expect(list[0].paragraph_id).toBe("p1-04-4ed9f6");
    expect(list[0].text).toBe("language representa- tion");
    expect(list[0].offset).toBe(map.byId("p1-04-4ed9f6")!.src_text.indexOf("language representa"));
    expect(list[0].note).toBe("ghi chú");
    expect(list[0].color).toBe("red");
  });

  it("makes one highlight per page for a selection across pages, note on the main part", async () => {
    const p2 = map.onPage(2)[1];
    const list = await highlightsFromSelection(
      "src",
      [
        { page: 1, rects: [[0.15, 0.49, 0.2, 0.5]], rotation: 0, text: "end" },
        { page: 2, rects: [p2.src_box], rotation: 0, text: p2.src_text.slice(0, 60) },
      ],
      map,
      async () => null,
      "blue",
      "n",
    );
    expect(list.map((h) => h.page)).toEqual([1, 2]);
    expect(list.map((h) => h.color)).toEqual(["blue", "blue"]);
    expect(list[1].paragraph_id).toBe(p2.id);
    expect(list[0].note).toBeUndefined();
    expect(list[1].note).toBe("n");
  });

  it("still saves by page when there is no map", async () => {
    const list = await highlightsFromSelection(
      "dst",
      [{ page: 3, rects: [[0.1, 0.1, 0.2, 0.2]], rotation: 0, text: "chữ" }],
      null,
      async () => null,
      "green",
    );
    expect(list[0]).toMatchObject({ paragraph_id: "", offset: -1, page: 3, side: "dst", color: "green" });
  });

  it("skips empty or whitespace-only parts", async () => {
    expect(
      await highlightsFromSelection(
        "src",
        [{ page: 1, rects: [[0, 0, 0.1, 0.1]], rotation: 0, text: "  \n " }],
        map,
        async () => null,
        "yellow",
      ),
    ).toEqual([]);
  });

  it("uses the page text to pick which repeated occurrence was selected", async () => {
    const m = mapOf(rec("p", "the cat and the dog", [[0.1, 0.1, 0.9, 0.2]]));
    const page = pageWith(["the cat and", "the dog"]);
    const sel = (y: number) => [{ page: 1, rects: [[0.1, y, 0.3, y + 0.02]] as Box[], rotation: 0 as const, text: "the" }];
    const [first] = await highlightsFromSelection("dst", sel(0.1), m, async () => page, "yellow");
    const [second] = await highlightsFromSelection("dst", sel(0.13), m, async () => page, "yellow");
    expect(first.offset).toBe(0);
    expect(second.offset).toBe(12);
  });
});

describe("highlightOfWords và paragraphHighlight", () => {
  const record = rec("p", "the cat and the dog", [[0.1, 0.1, 0.9, 0.2]]);
  const m = mapOf(record);

  it("tô đúng mấy chữ được chọn, không tô cả đoạn", async () => {
    const page = pageWith(["the cat and", "the dog"]);
    const made = await highlightOfWords("cat", "dst", record, m, async () => page, "blue");
    expect(made).toMatchObject({ paragraph_id: "p", text: "cat", offset: 4, color: "blue" });
    expect(made!.rects).toHaveLength(1);
    expect(await highlightOfWords("không có", "dst", record, m, async () => page, "blue")).toBeNull();
    expect(await highlightOfWords("cat", "dst", record, m, async () => null, "blue")).toBeNull();
  });

  it("highlight vài chữ không được tính là đánh dấu của cả đoạn", () => {
    const of = (text: string) => ({ id: text, paragraph_id: "p", side: "dst" as const, text }) as Highlight;
    expect(paragraphHighlight([of("cat")], record)).toBeNull();
    expect(paragraphHighlight([of("cat"), of("the cat and the dog")], record)?.id).toBe("the cat and the dog");
  });
});
