import { describe, expect, it, vi } from "vitest";
import { ParagraphMap } from "../pdf/parmap";
import type { ParagraphMapFile } from "../translate/sidecar";
import { type Action, type AppState, initialState, reducer } from "./store";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const run = (actions: Action[], from: AppState = initialState) => actions.reduce(reducer, from);
const mapAt = (run_started_at: string) =>
  new ParagraphMap({ version: 1, source_pdf: "b.pdf", run_started_at, paragraphs: [] } as ParagraphMapFile);

describe("paragraph map state", () => {
  it("loads, keeps the old map while reloading and remembers it as previous after a re-translation", () => {
    const first = mapAt("t1");
    let s = run([
      { type: "parmap_loading", outDir: "/a" },
      { type: "parmap_loaded", outDir: "/a", map: first },
    ]);
    expect(s.parmap).toMatchObject({ status: "ready", map: first, previous: null });
    s = reducer(s, { type: "parmap_loading", outDir: "/a" });
    expect(s.parmap.map).toBe(first); // cross-highlighting still works while reloading
    const second = mapAt("t2");
    s = reducer(s, { type: "parmap_loaded", outDir: "/a", map: second });
    expect(s.parmap).toMatchObject({ status: "ready", map: second, previous: first });
  });

  it("does not treat reloading the same run as a re-translation", () => {
    const s = run([
      { type: "parmap_loading", outDir: "/a" },
      { type: "parmap_loaded", outDir: "/a", map: mapAt("t1") },
      { type: "parmap_loading", outDir: "/a" },
      { type: "parmap_loaded", outDir: "/a", map: mapAt("t1") },
    ]);
    expect(s.parmap.previous).toBeNull();
  });

  it("reports an old translation without a map, and ignores late results for another folder", () => {
    let s = run([
      { type: "parmap_loading", outDir: "/a" },
      { type: "parmap_loaded", outDir: "/a", map: null },
    ]);
    expect(s.parmap.status).toBe("missing");
    s = reducer(s, { type: "parmap_loading", outDir: "/b" });
    s = reducer(s, { type: "parmap_loaded", outDir: "/a", map: mapAt("late") });
    expect(s.parmap).toMatchObject({ outDir: "/b", status: "loading", map: null });
    s = reducer(s, { type: "parmap_loaded", outDir: "/b", map: null, error: "JSON hỏng" });
    expect(s.parmap).toMatchObject({ status: "error", error: "JSON hỏng" });
  });

  it("hides the hint until another document is opened", () => {
    let s = run([
      { type: "parmap_loading", outDir: "/a" },
      { type: "parmap_loaded", outDir: "/a", map: null },
      { type: "parmap_hint_hidden" },
    ]);
    expect(s.parmap.hintHidden).toBe(true);
    s = reducer(s, { type: "parmap_loading", outDir: "/a" });
    expect(s.parmap.hintHidden).toBe(true);
    s = reducer(s, { type: "open_doc", path: "/x.pdf" });
    expect(s.parmap).toMatchObject({ status: "none", hintHidden: false });
  });
});

describe("chat and notices state", () => {
  it("opens the chat tab with a quote and focuses the input", () => {
    const context = { quote: "BERT", paragraphId: "p1" };
    const s = reducer(initialState, { type: "open_chat", context });
    expect(s.sidebar).toEqual({ open: true, tab: "chat" });
    expect(s.chatContext).toEqual(context);
    expect(s.chatFocus).toBe(1);
    expect(reducer(s, { type: "open_chat" }).chatContext).toEqual(context);
    expect(reducer(s, { type: "set_chat_context", context: null }).chatContext).toBeNull();
  });

  it("drops the quote when another document is opened", () => {
    const s = run([
      { type: "open_chat", context: { quote: "q" } },
      { type: "open_doc", path: "/x.pdf" },
    ]);
    expect(s.chatContext).toBeNull();
  });

  it("shows and dismisses notices; tracks the assistant state", () => {
    let s = reducer(initialState, { type: "set_notice", message: "Không lưu được ghi chú" });
    expect(s.notice).toBe("Không lưu được ghi chú");
    s = reducer(s, { type: "dismiss_notice" });
    expect(s.notice).toBeNull();
    expect(reducer(s, { type: "assist_state", state: { status: "failed", message: "x" } }).assist).toEqual({
      status: "failed",
      message: "x",
    });
  });
});

describe("readParagraphMap", () => {
  it("returns a map, null for an old translation, or an error", async () => {
    const { readParagraphMap } = await import("./controller");
    const ok = await readParagraphMap(
      "/a",
      async () =>
        ({
          version: 1,
          source_pdf: "b.pdf",
          run_started_at: "t",
          paragraphs: [{ id: "p", page: 1, src_box: [0, 0, 1, 1], source_key: "k" }],
        }) as never,
    );
    expect(ok.map?.size).toBe(1);
    expect(await readParagraphMap("/a", async () => null)).toEqual({ map: null });
    expect((await readParagraphMap("/a", async () => ({ version: 9 }) as never)).error).toContain("sai dạng");
    expect((await readParagraphMap("/a", () => Promise.reject(new Error("đọc lỗi")))).error).toContain("đọc lỗi");
  });
});
