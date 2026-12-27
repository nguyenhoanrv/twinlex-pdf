// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { toast } from "sonner";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Toaster } from "@/components/ui/sonner";
import fixture from "../pdf/fixtures/bert-paragraphs.json";
import type { PaneSelection, ParagraphClick } from "../pdf/overlay";
import { ParagraphMap, parseParagraphMap } from "../pdf/parmap";
import type { Reader } from "../pdf/reader";
import type { Controller } from "../state/controller";
import { NotesStore } from "../state/notes";
import { initialState } from "../state/store";
import { settle } from "../test/fake-assist";
import type { TranslateResult } from "../translate/client";
import type { NotesFile } from "../translate/sidecar";
import type { ChatThread } from "./sidebar/chat-runtime";
import { selectionKeyFor, spansParagraphs, useReading } from "./use-reading";

afterEach(() => {
  cleanup();
  toast.dismiss();
});

/** Fake reader: keeps the selection and paragraph-click listeners so tests can fire events like `Overlay` does. */
function fakeReader() {
  const on: { select?: (s: PaneSelection | null) => void; click?: (c: ParagraphClick | null) => void; dismiss?: () => void } = {};
  const overlay = {
    setMode: vi.fn(),
    setMap: vi.fn(),
    setHighlights: vi.fn(),
    setMarks: vi.fn(),
    setPreviews: vi.fn(),
    clearActive: vi.fn(),
    spotlight: vi.fn(),
    getMap: () => null,
    pageText: async () => null,
    onSelect: (fn: (s: PaneSelection | null) => void) => ((on.select = fn), () => undefined),
    onParagraphClick: (fn: (c: ParagraphClick | null) => void) => ((on.click = fn), () => undefined),
    onDismiss: (fn: () => void) => ((on.dismiss = fn), () => undefined),
    onRejectedClick: () => () => undefined,
    activate: vi.fn(),
    paragraphAt: () => null,
  };
  const snapshot = { page: 1, pages: 1, scale: 1, syncOn: true, docs: 1 };
  // only the parts `useReading` uses; the rest of Reader is not called in these cases
  const reader = { overlay, rightTag: null, subscribe: () => () => undefined, getSnapshot: () => snapshot } as unknown as Reader;
  return {
    reader,
    overlay,
    select: (s: PaneSelection | null) => act(() => on.select!(s)),
    click: (c: ParagraphClick | null) => act(() => on.click!(c)),
    dismiss: () => act(() => on.dismiss!()),
  };
}

async function setup(chat: ChatThread | null = null) {
  const files: Record<string, NotesFile> = { "/d": { version: 2, highlights: [] } };
  const notes = new NotesStore("/d", () => undefined, {
    load: async (d) => files[d],
    save: async (d, n) => void (files[d] = JSON.parse(JSON.stringify(n))),
  });
  await notes.load();
  const result = { out_dir: "/d" } as TranslateResult;
  const dispatch = vi.fn();
  // Fake controller: `useReading` only reads state, notes, dispatch, overrides, userGlossary, baseline
  const controller = {
    state: { ...initialState, translation: { mono: "/d/a.vi.pdf", result, date: "2026-11-24" } },
    dispatch,
    notes,
    overrides: null,
    userGlossary: null,
    baseline: null,
  } as unknown as Controller;
  const r = fakeReader();
  const hook = renderHook(() => useReading(r.reader, controller, chat));
  return { ...r, hook, notes, files, dispatch };
}

const selection = (text: string, y = 0.1): PaneSelection => ({
  side: "dst",
  text,
  parts: [{ page: 1, rects: [[0.1, y, 0.3, y + 0.02]], rotation: 0, text }],
  paragraph: null,
  anchor: { top: 300, bottom: 320, left: 100, right: 300 },
  origin: "drag",
});

const press = (key: string, target: EventTarget = document.body) =>
  act(() => void target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })));

describe("useReading: highlight 4 màu", () => {
  it("H dùng màu gần nhất: mặc định vàng, sau khi chọn ô đỏ thì H là đỏ", async () => {
    const t = await setup();
    t.select(selection("BERT"));
    press("h");
    await act(() => settle());
    expect(t.notes.items.map((h) => h.color)).toEqual(["yellow"]);
    expect(t.hook.result.current.selection).toBeNull();

    t.select(selection("Transformer", 0.3));
    act(() => t.hook.result.current.toolbar.highlight("red"));
    await act(() => settle());
    expect(t.hook.result.current.lastColor).toBe("red");

    t.select(selection("attention", 0.5));
    press("H");
    await act(() => settle());
    expect(t.notes.items.map((h) => [h.text, h.color])).toEqual([
      ["BERT", "yellow"],
      ["Transformer", "red"],
      ["attention", "red"],
    ]);
    await t.notes.flush();
    expect(t.files["/d"].highlights.map((h) => h.color)).toEqual(["yellow", "red", "red"]);
  });

  it("H, N, E không chạy khi đang gõ trong ô nhập hay khi không có vùng chọn", async () => {
    const t = await setup();
    press("h");
    t.select(selection("BERT"));
    const input = document.createElement("input");
    document.body.append(input);
    press("h", input);
    press("n", input);
    await act(() => settle());
    expect(t.notes.items).toEqual([]);
    expect(t.hook.result.current.composing).toBeNull();
    press("n");
    expect(t.hook.result.current.composing).toMatchObject({ kind: "selection", color: "yellow" });
    input.remove();
  });

  it("E mở thẻ Giải thích cho vùng chọn; highlight lại cùng chỗ bằng màu khác là đổi màu", async () => {
    const t = await setup();
    t.select(selection("BERT"));
    press("e");
    expect(t.hook.result.current.explain?.target.text).toBe("BERT");
    t.select(selection("BERT"));
    act(() => t.hook.result.current.toolbar.highlight("blue"));
    await act(() => settle());
    t.select(selection("BERT"));
    act(() => t.hook.result.current.toolbar.highlight("green"));
    await act(() => settle());
    expect(t.notes.items.map((h) => h.color)).toEqual(["green"]);
  });

  it("bấm vào highlight không thuộc đoạn nào mở thẻ Ghi chú của nó; đổi màu lưu đúng color ngay", async () => {
    const t = await setup();
    t.select(selection("BERT"));
    act(() => t.hook.result.current.toolbar.highlight("yellow"));
    await act(() => settle());
    const id = t.notes.items[0].id;
    t.click({ id: "", side: "dst", x: 120, y: 310, highlightId: id });
    const r = t.hook.result.current;
    expect(r.composing).toMatchObject({ kind: "highlight", id });
    expect(r.composingHighlight?.id).toBe(id);
    expect(r.selection).toBeNull();
    act(() => r.highlightActions(r.composingHighlight!).color("blue"));
    await t.notes.flush();
    expect(t.files["/d"].highlights[0].color).toBe("blue");
    expect(t.hook.result.current.lastColor).toBe("blue");
    // a highlight deleted elsewhere (Notes tab) closes the card
    act(() => t.notes.remove(id));
    expect(t.hook.result.current.composing).toBeNull();
  });

  it("Bỏ highlight có toast Hoàn tác; Hoàn tác đặt lại đúng highlight", async () => {
    render(<Toaster />);
    const t = await setup();
    t.select(selection("BERT"));
    act(() => t.hook.result.current.toolbar.highlight("red"));
    await act(() => settle());
    const before = t.notes.items[0];
    t.click({ id: "", side: "dst", x: 120, y: 310, highlightId: before.id });
    act(() => t.hook.result.current.highlightActions(t.hook.result.current.composingHighlight!).remove());
    expect(t.notes.items).toEqual([]);
    expect(t.hook.result.current.composing).toBeNull();
    expect(await screen.findByText("Đã bỏ highlight")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Hoàn tác" }));
    await act(() => settle());
    expect(t.notes.items).toEqual([before]);
    await t.notes.flush();
    expect(t.files["/d"].highlights).toEqual([before]);
  });

  it("highlight xong có toast Đã highlight với Thêm ghi chú mở thẻ của highlight đó", async () => {
    render(<Toaster />);
    const t = await setup();
    t.select(selection("BERT"));
    act(() => t.hook.result.current.toolbar.highlight("green"));
    expect(await screen.findByText("Đã highlight")).toBeTruthy();
    expect(screen.getByText("Ghi nhớ")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Thêm ghi chú" }));
    expect(t.hook.result.current.composing).toMatchObject({ kind: "highlight", id: t.notes.items[0].id });
  });

  it("lưu giải thích thành ghi chú: tạo highlight có ghi chú, toast có Xem mở tab Ghi chú", async () => {
    render(<Toaster />);
    const t = await setup();
    t.select(selection("BERT"));
    act(() => t.hook.result.current.toolbar.explain());
    const open = t.hook.result.current.explain!;
    let ok = false;
    await act(async () => void (ok = await t.hook.result.current.saveExplain(open, "BERT là mô hình.")));
    expect(ok).toBe(true);
    expect(t.notes.items).toMatchObject([{ text: "BERT", note: "BERT là mô hình.", color: "yellow" }]);
    expect(await screen.findByText("Đã lưu giải thích thành ghi chú")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Xem" }));
    expect(t.dispatch).toHaveBeenCalledWith({ type: "set_sidebar", open: true, tab: "notes" });
  });

  it("Hỏi tiếp từ thẻ Giải thích: mở đầu chat của tài liệu bằng lời giải thích, mở tab Hỏi AI với vùng chọn, đóng thẻ", async () => {
    const seedFromExplain = vi.fn(() => true);
    const t = await setup({ seedFromExplain } as unknown as ChatThread);
    t.select(selection("BERT"));
    act(() => t.hook.result.current.toolbar.explain());
    const open = t.hook.result.current.explain!;
    act(() => t.hook.result.current.followUp(open, "BERT là mô hình."));
    expect(seedFromExplain).toHaveBeenCalledWith({ quote: "BERT", paragraphId: undefined, side: "dst" }, "BERT là mô hình.");
    expect(t.dispatch).toHaveBeenCalledWith({ type: "open_chat", context: { quote: "BERT", paragraphId: undefined, side: "dst" } });
    expect(t.hook.result.current.explain).toBeNull();
  });

  it("bấm một đoạn thường bên bản dịch không có highlight: không mở thẻ Ghi chú", async () => {
    const t = await setup();
    t.click({ id: "p1", side: "dst", x: 10, y: 10 });
    expect(t.hook.result.current.composing).toBeNull();
  });
});

describe("useReading: thẻ đoạn", () => {
  const para = new ParagraphMap(parseParagraphMap(fixture)!).onPage(1)[0];
  const clicked = (highlightId?: string): PaneSelection => ({
    ...selection("Cả đoạn"),
    origin: "click",
    paragraph: para,
    highlightId,
  });

  it("bấm một đoạn mở thẻ, không mở thanh nhỏ; ô màu đánh dấu đoạn và gắn thẻ với highlight đó", async () => {
    const t = await setup();
    t.select(clicked());
    expect(t.hook.result.current.selection).toBeNull();
    expect(t.hook.result.current.card).toMatchObject({ mode: "view", highlightId: null });
    expect(t.overlay.activate).toHaveBeenLastCalledWith(para.id, ["src", "dst"]);
    expect(t.overlay.spotlight).toHaveBeenLastCalledWith(para.id);
    act(() => t.hook.result.current.cardActions.color("blue"));
    await act(() => settle());
    expect(t.notes.items.map((h) => h.color)).toEqual(["blue"]);
    expect(t.hook.result.current.cardHighlight?.id).toBe(t.notes.items[0].id);
    act(() => t.hook.result.current.cardActions.color("red"));
    expect(t.notes.items.map((h) => h.color)).toEqual(["red"]);
    act(() => t.hook.result.current.cardActions.unmark());
    expect(t.notes.items).toEqual([]);
    expect(t.hook.result.current.card?.highlightId).toBeNull();
  });

  it("phím N mở ghi chú trong thẻ; đang gõ thì bấm đoạn khác hay cuộn không đổi thẻ", async () => {
    const t = await setup();
    t.select(clicked());
    press("n");
    const key = t.hook.result.current.card!.key;
    expect(t.hook.result.current.card?.mode).toBe("note");
    t.select(clicked());
    t.dismiss();
    expect(t.hook.result.current.card).toMatchObject({ key, mode: "note" });
    await act(() => t.hook.result.current.cardActions.saveNote("ý chính"));
    expect(t.notes.items).toMatchObject([{ note: "ý chính", color: "yellow" }]);
    expect(t.hook.result.current.card?.mode).toBe("view");
    t.dismiss();
    expect(t.hook.result.current.card).toBeNull();
  });

  it("đoạn đã đánh dấu ở bản dịch: bấm cùng đoạn ở bản gốc vẫn thấy màu và ghi chú, không thêm highlight thứ hai", async () => {
    const t = await setup();
    // highlights are tied to their paragraph through the map
    t.overlay.getMap = () => new ParagraphMap(parseParagraphMap(fixture)!) as never;
    t.select({ ...selection(para.dst_text), origin: "click", paragraph: para });
    act(() => t.hook.result.current.cardActions.color("green"));
    await act(() => settle());
    t.dismiss();
    t.select({ ...selection(para.src_text), side: "src", origin: "click", paragraph: para, parts: [] });
    expect(t.hook.result.current.cardHighlight?.id).toBe(t.notes.items[0].id);
    act(() => t.hook.result.current.cardActions.color("red"));
    await act(() => settle());
    expect(t.notes.items.map((h) => h.color)).toEqual(["red"]);
  });

  it("lưu giải thích của vài chữ bôi trong thẻ: không thêm highlight cả đoạn, ghi chú nêu rõ chữ nào", async () => {
    const t = await setup();
    t.select({ ...selection(para.dst_text), origin: "click", paragraph: para });
    act(() => t.hook.result.current.cardActions.color("yellow"));
    await act(() => settle());
    act(() => t.hook.result.current.cardActions.explain({ text: "BERT", side: "dst" }));
    const open = t.hook.result.current.card!.explain!;
    expect(open.saveTo.kind).toBe("words");
    await act(async () => void (await t.hook.result.current.saveExplain(open, "giải thích")));
    // no page text in this fake reader, so the words cannot be boxed
    expect(t.notes.items).toHaveLength(1);
    expect(t.notes.items[0].note).toBe("“BERT”: giải thích");
  });

  it("bôi đen thì đóng thẻ đang xem và hiện thanh nhỏ", async () => {
    const t = await setup();
    t.select(clicked());
    t.select(selection("BERT"));
    expect(t.hook.result.current.card).toBeNull();
    expect(t.hook.result.current.selection?.text).toBe("BERT");
  });
});

describe("spansParagraphs và selectionKeyFor", () => {
  const map = new ParagraphMap(parseParagraphMap(fixture)!);
  const [a, b] = map.onPage(1).filter((p) => p.dst_boxes.length);

  it("vùng chọn trong một đoạn: không; vắt qua hai đoạn: có", () => {
    const part = (boxes: number[][]) => ({ page: 1, rects: boxes as [number, number, number, number][], rotation: 0 as const, text: "x" });
    const one: PaneSelection = {
      side: "dst",
      text: "x",
      parts: [part([map.boxes(a, "dst")[0]])],
      paragraph: a,
      anchor: { top: 0, bottom: 0, left: 0, right: 0 },
      origin: "drag",
    };
    expect(spansParagraphs(map, one)).toBe(false);
    const two = { ...one, parts: [part([map.boxes(a, "dst")[0], map.boxes(b, "dst")[0]])] };
    expect(spansParagraphs(map, two)).toBe(true);
  });

  it("chỉ phím một chữ không kèm ⌘, Ctrl, Alt và không đang soạn chữ", () => {
    const k = (key: string, extra: Partial<KeyboardEvent> = {}) => ({
      key,
      metaKey: false,
      ctrlKey: false,
      altKey: false,
      isComposing: false,
      ...extra,
    });
    expect(selectionKeyFor(k("h"))).toBe("highlight");
    expect(selectionKeyFor(k("N"))).toBe("note");
    expect(selectionKeyFor(k("e"))).toBe("explain");
    expect(selectionKeyFor(k("h", { metaKey: true }))).toBeNull();
    expect(selectionKeyFor(k("e", { isComposing: true }))).toBeNull();
    expect(selectionKeyFor(k("x"))).toBeNull();
  });
});
