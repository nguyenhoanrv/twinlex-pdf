// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Highlight } from "../translate/sidecar";
import fixture from "./fixtures/bert-paragraphs.json";
import { hitHighlight, Overlay, type PaneSelection, type UntranslatedBanner } from "./overlay";
import { fromRanges } from "./page-set";
import { ParagraphMap, parseParagraphMap, type Rotation, rotateBox, rotatePoint } from "./parmap";
import type { SyncScroll } from "./sync-scroll";
import type { PdfPane } from "./viewer";

const map = () => new ParagraphMap(parseParagraphMap(fixture)!);

const PAGE_W = 600;
const PAGE_H = 800;
const GAP = 10;

/** Fake PDF.js frame: `.page` divs stacked vertically, a scrollable container, a minimal eventBus. */
function fakePane(pages: number, rotation: Rotation = 0) {
  const container = document.createElement("div");
  document.body.append(container);
  const handlers = new Map<string, ((e: { pageNumber: number }) => void)[]>();
  const views = Array.from({ length: pages }, (_, i) => {
    const div = document.createElement("div");
    div.className = "page";
    div.dataset.pageNumber = String(i + 1);
    const top = i * (PAGE_H + GAP);
    Object.defineProperty(div, "offsetTop", { value: top });
    Object.defineProperty(div, "clientTop", { value: 0 });
    Object.defineProperty(div, "clientLeft", { value: 0 });
    Object.defineProperty(div, "clientWidth", { value: PAGE_W });
    Object.defineProperty(div, "clientHeight", { value: PAGE_H });
    div.getBoundingClientRect = () =>
      ({
        left: 0,
        top: top - container.scrollTop,
        width: PAGE_W,
        height: PAGE_H,
        right: PAGE_W,
        bottom: top - container.scrollTop + PAGE_H,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      }) as DOMRect;
    const text = document.createElement("div");
    text.className = "textLayer";
    div.append(text);
    container.append(div);
    return { div, viewport: { rotation }, renderingState: 3 };
  });
  Object.defineProperty(container, "clientHeight", { value: 700 });
  const pane = {
    container,
    doc: {},
    viewer: { getPageView: (i: number) => views[i], pagesCount: pages, currentPageNumber: 1 },
    eventBus: {
      on: (name: string, fn: (e: { pageNumber: number }) => void) => handlers.set(name, [...(handlers.get(name) ?? []), fn]),
    },
  } as unknown as PdfPane;
  const fire = (name: string, pageNumber: number) => handlers.get(name)?.forEach((fn) => fn({ pageNumber }));
  return { pane, views, fire };
}

function setup(rotation: Rotation = 0) {
  const src = fakePane(2, rotation);
  const dst = fakePane(2, rotation);
  const scrolled: { pane: PdfPane; top: number }[] = [];
  const sync = { scrollPane: (pane: PdfPane, top: number) => scrolled.push({ pane, top }) } as unknown as SyncScroll;
  const overlay = new Overlay({ src: src.pane, dst: dst.pane }, sync);
  overlay.setMode("split");
  overlay.setMap(map());
  return { src, dst, overlay, scrolled };
}

const boxes = (pageDiv: HTMLElement, cls: string) =>
  Array.from(pageDiv.querySelectorAll<HTMLElement>(`.pt-layer > .${cls}`)).map((el) =>
    [el.style.left, el.style.top, el.style.width, el.style.height].map((v) => parseFloat(v) / 100),
  );

afterEach(() => {
  document.body.replaceChildren();
});

const hl = (over: Partial<Highlight> = {}): Highlight => ({
  id: "h1",
  paragraph_id: "p1-03-d79da3",
  side: "src",
  page: 1,
  color: "yellow",
  rects: [[0.27, 0.268, 0.34, 0.277]],
  text: "Abstract",
  offset: 0,
  created_at: "",
  ...over,
});

describe("Overlay drawing", () => {
  it("draws the exact selection on its side and the whole paragraph faintly on the other", () => {
    const { src, dst, overlay } = setup();
    overlay.setHighlights([hl()]);
    const mine = boxes(src.views[0].div, "pt-hl");
    expect(mine).toHaveLength(1);
    mine[0].forEach((v, i) => expect(v).toBeCloseTo([0.27, 0.268, 0.07, 0.009][i], 4));
    const other = boxes(dst.views[0].div, "pt-hl-soft");
    expect(other).toHaveLength(1);
    expect(other[0][2]).toBeCloseTo(0.50803 - 0.2671, 4); // translated box of "Abstract"
    expect(boxes(src.views[1].div, "pt-hl")).toHaveLength(0);
  });

  it("leaves pages without pixels alone and draws them once PDF.js has rendered them", () => {
    const { src, overlay } = setup();
    src.views[0].renderingState = 0;
    overlay.setHighlights([hl()]);
    expect(boxes(src.views[0].div, "pt-hl")).toHaveLength(0);
    src.views[0].renderingState = 3;
    src.fire("pagerendered", 1);
    expect(boxes(src.views[0].div, "pt-hl")).toHaveLength(1);
  });

  it("keeps what the translation shows until the new version of its PDF is open; the original changes at once", () => {
    const { src, dst, overlay } = setup();
    overlay.setHighlights([hl()]);
    const release = overlay.holdTranslation();
    overlay.setHighlights([]);
    expect(boxes(src.views[0].div, "pt-hl")).toHaveLength(0);
    expect(boxes(dst.views[0].div, "pt-hl-soft")).toHaveLength(1);
    release();
    expect(boxes(dst.views[0].div, "pt-hl-soft")).toHaveLength(0);
  });

  it("puts the layer above the text layer and never takes pointer events away", () => {
    const { src, overlay } = setup();
    overlay.setHighlights([hl()]);
    const page = src.views[0].div;
    expect(page.lastElementChild?.classList.contains("pt-layer")).toBe(true);
    expect(page.querySelector(".pt-layer")?.getAttribute("aria-hidden")).toBe("true");
  });

  it("redraws after PDF.js re-renders a page (zoom wipes foreign layers)", () => {
    const { src, overlay } = setup();
    overlay.setHighlights([hl()]);
    src.views[0].div.querySelector(".pt-layer")!.remove(); // PDFPageView.reset
    src.fire("pagerendered", 1);
    expect(boxes(src.views[0].div, "pt-hl")).toHaveLength(1);
  });

  it("marks highlights that need review and removes layers that became empty", () => {
    const { src, dst, overlay } = setup();
    overlay.setHighlights([hl({ side: "dst", needs_review: true, rects: [[0.2, 0.2, 0.5, 0.3]] })]);
    expect(dst.views[0].div.querySelectorAll(".pt-review")).toHaveLength(1);
    expect(boxes(src.views[0].div, "pt-hl-soft")).toHaveLength(1);
    overlay.setHighlights([]);
    expect(dst.views[0].div.querySelector(".pt-layer")).toBeNull();
    expect(src.views[0].div.querySelector(".pt-layer")).toBeNull();
  });

  it("paints each highlight in its own colour on both sides", () => {
    const { src, dst, overlay } = setup();
    overlay.setHighlights([hl({ color: "red" }), hl({ id: "h2", color: "green", rects: [[0.28, 0.268, 0.3, 0.277]], text: "bs" })]);
    const classes = (div: HTMLElement, cls: string) => Array.from(div.querySelectorAll(`.pt-layer > .${cls}`)).map((el) => el.className);
    expect(classes(src.views[0].div, "pt-hl")).toEqual(["pt-hl pt-color-red", "pt-hl pt-color-green"]);
    expect(classes(dst.views[0].div, "pt-hl-soft")).toEqual(["pt-hl-soft pt-color-red", "pt-hl-soft pt-color-green"]);
  });

  it("đổi màu một highlight vẽ lại ngay ô sáng của nó bằng màu mới, giữ mã highlight", () => {
    const { src, overlay } = setup();
    overlay.setHighlights([hl({ color: "yellow" })]);
    overlay.setHighlights([hl({ color: "blue" })]);
    const drawn = Array.from(src.views[0].div.querySelectorAll<HTMLElement>(".pt-layer > .pt-hl"));
    expect(drawn.map((el) => [el.className, el.dataset.highlight])).toEqual([["pt-hl pt-color-blue", "h1"]]);
  });

  it("draws overlapping highlights separately", () => {
    const { src, overlay } = setup();
    overlay.setHighlights([hl(), hl({ id: "h2", rects: [[0.28, 0.268, 0.3, 0.277]], text: "bs" })]);
    expect(boxes(src.views[0].div, "pt-hl")).toHaveLength(2);
  });

  it("rotates map boxes to the displayed page", () => {
    const { dst, overlay } = setup(90);
    overlay.setHighlights([hl()]);
    const shown = rotateBox([0.2671, 0.26755, 0.50803, 0.28081], 90);
    const [x, y, w, h] = boxes(dst.views[0].div, "pt-hl-soft")[0];
    [x, y, x + w, y + h].forEach((v, i) => expect(v).toBeCloseTo(shown[i], 4));
  });

  it("draws nothing outside the split view", () => {
    const { src, overlay } = setup();
    overlay.setHighlights([hl()]);
    overlay.setMode("off");
    expect(src.views[0].div.querySelector(".pt-layer")).toBeNull();
  });
});

describe("Overlay interaction", () => {
  const click = (el: HTMLElement, x: number, y: number) => {
    el.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: x, clientY: y, button: 0 }));
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, clientX: x, clientY: y, button: 0 }));
  };

  it("a click on a paragraph lights it on both sides; a click elsewhere turns it off", () => {
    const { src, dst, overlay } = setup();
    click(src.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    expect(boxes(src.views[0].div, "pt-active")).toHaveLength(1);
    expect(boxes(dst.views[0].div, "pt-active")).toHaveLength(1);
    click(src.views[0].div.querySelector(".textLayer")!, 0.9 * PAGE_W, 0.95 * PAGE_H);
    expect(src.views[0].div.querySelector(".pt-active")).toBeNull();
    expect(overlay.getMode()).toBe("split");
  });

  it("spotlight dims both panes around one paragraph and is removed again", () => {
    const { src, dst, overlay } = setup();
    click(src.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    const id = map()
      .onPage(1)
      .find((p) => p.dst_boxes.length)!.id;
    overlay.spotlight(id);
    for (const pane of [src, dst]) {
      expect(pane.pane.container.classList.contains("pt-dim")).toBe(true);
      expect(pane.views[0].div.querySelectorAll(".pt-spot > div")).toHaveLength(1);
      expect(pane.views[1].div.querySelector(".pt-spot")).toBeNull();
    }
    overlay.spotlight(null);
    expect(src.pane.container.classList.contains("pt-dim")).toBe(false);
    expect(dst.views[0].div.querySelector(".pt-spot")).toBeNull();
  });

  it("a drag is not a click", () => {
    const { src } = setup();
    const el = src.views[0].div.querySelector(".textLayer")!;
    el.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: 100, clientY: 200, button: 0 }));
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, clientX: 0.3 * PAGE_W, clientY: 0.272 * PAGE_H, button: 0 }));
    expect(src.views[0].div.querySelector(".pt-active")).toBeNull();
  });

  it("does nothing without a map (old translation)", () => {
    const { src, overlay } = setup();
    overlay.setMap(null);
    click(src.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    expect(src.views[0].div.querySelector(".pt-active")).toBeNull();
  });

  it("báo đoạn vừa bấm và báo null khi bấm ra ngoài", () => {
    const { src, dst, overlay } = setup();
    const clicks: unknown[] = [];
    const off = overlay.onParagraphClick((c) => clicks.push(c));
    click(dst.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    expect(clicks[0]).toEqual({ id: "p1-03-d79da3", side: "dst", x: 0.3 * PAGE_W, y: 0.272 * PAGE_H });
    click(src.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    expect(clicks[1]).toMatchObject({ id: "p1-03-d79da3", side: "src" });
    click(dst.views[0].div.querySelector(".textLayer")!, 0.9 * PAGE_W, 0.95 * PAGE_H);
    expect(clicks[2]).toBeNull();
    off();
    click(dst.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    expect(clicks).toHaveLength(3);
  });

  it("bấm vào highlight báo kèm mã highlight của đúng bên; bấm chỗ không có highlight thì không", () => {
    const { src, dst, overlay } = setup();
    overlay.setHighlights([hl()]);
    const clicks: (import("./overlay").ParagraphClick | null)[] = [];
    overlay.onParagraphClick((c) => clicks.push(c));
    click(src.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    expect(clicks[0]).toMatchObject({ side: "src", highlightId: "h1" });
    // same paragraph but outside the highlight box: paragraph yes, highlight no
    click(src.views[0].div.querySelector(".textLayer")!, 0.5 * PAGE_W, 0.272 * PAGE_H);
    expect(clicks[1]?.highlightId).toBeUndefined();
    // a highlight on the source side does not catch clicks on the translated side
    click(dst.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    expect(clicks[2]?.highlightId).toBeUndefined();
  });

  it("rê chuột làm sáng nhạt đoạn ở hai bên mà không đổi đoạn đang chọn; đang kéo thì tắt", async () => {
    const { src, dst, overlay } = setup();
    const frame = () => new Promise((done) => requestAnimationFrame(() => done(null)));
    const move = (buttons: number, x: number, y: number) =>
      dst.views[0].div
        .querySelector(".textLayer")!
        .dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: x, clientY: y, buttons }));
    let changes = 0;
    overlay.onLinkChange(() => changes++);
    move(0, 0.3 * PAGE_W, 0.272 * PAGE_H);
    await frame();
    expect(overlay.linked()).toBe("p1-03-d79da3");
    expect(src.views[0].div.querySelectorAll(".pt-hover").length).toBeGreaterThan(0);
    expect(dst.views[0].div.querySelectorAll(".pt-hover").length).toBeGreaterThan(0);
    expect(dst.views[0].div.querySelector(".pt-active")).toBeNull();
    move(0, 0.31 * PAGE_W, 0.272 * PAGE_H);
    await frame();
    expect(changes).toBe(1);
    move(1, 0.3 * PAGE_W, 0.272 * PAGE_H);
    await frame();
    expect(overlay.linked()).toBeNull();
    expect(dst.views[0].div.querySelector(".pt-hover")).toBeNull();
  });

  it("screenBox và paragraphAt cho vị trí đoạn trên màn hình, và null khi không có đoạn", () => {
    const { overlay } = setup();
    const id = "p1-03-d79da3";
    const box = overlay.screenBox(id, "dst")!;
    expect(box.top).toBeLessThan(0.272 * PAGE_H);
    expect(box.bottom).toBeGreaterThan(0.272 * PAGE_H);
    expect(overlay.paragraphAt(id, "dst")).toMatchObject({ origin: "click", side: "dst", paragraph: { id }, anchor: box });
    expect(overlay.screenBox("khong-co", "dst")).toBeNull();
    expect(overlay.paragraphAt("khong-co", "dst")).toBeNull();
  });

  it("bấm một đoạn rồi thả chuột: cả đoạn thành vùng chọn (khung và chữ của đoạn khi lớp chữ chưa vẽ), chỉ trao một lần", () => {
    const { dst, overlay } = setup();
    const got: (PaneSelection | null)[] = [];
    overlay.onSelect((s) => got.push(s));
    window.getSelection()!.removeAllRanges();
    click(dst.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    overlay.readSelection();
    overlay.readSelection();
    const p = map().byId("p1-03-d79da3")!;
    expect(got[0]).toMatchObject({ side: "dst", text: p.dst_text.normalize("NFC").replace(/\s+/gu, " ").trim(), paragraph: { id: p.id } });
    expect(got[0]!.parts).toEqual([{ page: 1, rotation: 0, rects: p.dst_boxes, text: got[0]!.text }]);
    expect(got[0]!.anchor.top).toBeCloseTo(Math.min(...p.dst_boxes.map((b) => b[1])) * PAGE_H, 4);
    expect(got[0]!.anchor.right).toBeCloseTo(Math.max(...p.dst_boxes.map((b) => b[2])) * PAGE_W, 4);
    expect(got[1]).toBeNull();
    // the paragraph stays lit on the side that was clicked too
    expect(boxes(dst.views[0].div, "pt-active").length).toBeGreaterThan(0);
  });

  it("bấm một đoạn đã vẽ lớp chữ: lấy đúng các dòng chữ nằm trong đoạn, bỏ chữ ngoài đoạn", () => {
    const { dst, overlay } = setup();
    const p = map().byId("p1-03-d79da3")!;
    const [x0, y0, x1, y1] = p.dst_boxes[0];
    const layer = dst.views[0].div.querySelector(".textLayer")!;
    const span = (text: string, r: number[]) => {
      const el = document.createElement("span");
      el.textContent = text;
      el.dataset.r = r.join(",");
      layer.append(el);
    };
    span("Tóm tắt", [x0 * PAGE_W, y0 * PAGE_H, (x1 - x0) * PAGE_W, (y1 - y0) * PAGE_H]);
    span("chân trang", [0.1 * PAGE_W, 0.97 * PAGE_H, 0.2 * PAGE_W, 0.01 * PAGE_H]);
    const rects = vi.spyOn(Range.prototype, "getClientRects").mockImplementation(function (this: Range) {
      const [left, top, width, height] = (this.startContainer.parentElement as HTMLElement).dataset.r!.split(",").map(Number);
      return [{ left, top, width, height }] as unknown as DOMRectList;
    });
    const got: (PaneSelection | null)[] = [];
    overlay.onSelect((s) => got.push(s));
    window.getSelection()!.removeAllRanges();
    click(layer as HTMLElement, (x0 + 0.01) * PAGE_W, ((y0 + y1) / 2) * PAGE_H);
    overlay.readSelection();
    rects.mockRestore();
    expect(got[0]?.text).toBe("Tóm tắt");
    expect(got[0]?.parts[0].rects).toHaveLength(1);
    got[0]!.parts[0].rects[0].forEach((v, i) => expect(v).toBeCloseTo([x0, y0, x1, y1][i], 4));
  });

  it("bấm vào highlight thành vùng chọn cả đoạn, kèm highlight đó (thẻ đoạn làm việc trên nó)", () => {
    const { src, overlay } = setup();
    overlay.setHighlights([hl()]);
    const got: (PaneSelection | null)[] = [];
    overlay.onSelect((s) => got.push(s));
    window.getSelection()!.removeAllRanges();
    click(src.views[0].div.querySelector(".textLayer")!, 0.3 * PAGE_W, 0.272 * PAGE_H);
    overlay.readSelection();
    expect(got[0]).toMatchObject({ origin: "click", highlightId: hl().id });
  });

  it("hitHighlight: cái tạo sau nằm trên, khác trang hay khác bên thì bỏ qua", () => {
    const a = hl({ id: "a" });
    const b = hl({ id: "b" });
    expect(hitHighlight([a, b], "src", 1, 0.3, 0.272)?.id).toBe("b");
    expect(hitHighlight([a, b], "src", 2, 0.3, 0.272)).toBeNull();
    expect(hitHighlight([a, b], "dst", 1, 0.3, 0.272)).toBeNull();
    expect(hitHighlight([], "src", 1, 0.3, 0.272)).toBeNull();
  });

  it("đoạn đã sửa chưa dựng lại có gạch đứt theo khung đích, chỉ bên dịch; bản bị từ chối có gạch lượn sóng và nhãn bấm được", () => {
    const { src, dst, overlay } = setup();
    overlay.setMarks(
      new Map([
        ["p1-03-d79da3", "edited"],
        ["p2-01-khongco", "edited"],
      ]),
    );
    const p = map().byId("p1-03-d79da3")!;
    const lines = dst.views[0].div.querySelectorAll<HTMLElement>(".pt-layer > .pt-edited");
    expect(lines).toHaveLength(p.dst_boxes.length);
    expect(parseFloat(lines[0].style.left) / 100).toBeCloseTo(p.dst_boxes[0][0], 4);
    expect(parseFloat(lines[0].style.top) / 100).toBeCloseTo(p.dst_boxes[0][1], 4);
    expect(src.views[0].div.querySelector(".pt-edited")).toBeNull();
    expect(dst.views[0].div.querySelector(".pt-flags")).toBeNull();

    overlay.setMarks(new Map([["p1-03-d79da3", "rejected"]]));
    expect(dst.views[0].div.querySelectorAll(".pt-layer > .pt-rejected")).toHaveLength(p.dst_boxes.length);
    expect(dst.views[0].div.querySelector(".pt-edited")).toBeNull();
    const flags = dst.views[0].div.querySelector<HTMLElement>(":scope > .pt-flags")!;
    expect(flags.classList.contains("pt-ui")).toBe(true);
    expect(flags.getAttribute("aria-hidden")).toBeNull();
    const flag = flags.querySelector<HTMLButtonElement>("button")!;
    expect(flag.textContent).toBe("Bị từ chối");
    expect(parseFloat(flag.style.left) / 100).toBeCloseTo(p.dst_boxes[0][0], 4);
    const got: unknown[] = [];
    const clicks: unknown[] = [];
    overlay.onRejectedClick((c) => got.push(c));
    overlay.onParagraphClick((c) => clicks.push(c));
    flag.click();
    expect(got).toEqual([expect.objectContaining({ id: "p1-03-d79da3", anchor: expect.any(Object) })]);
    expect(clicks).toEqual([]); // clicking the label is not clicking the paragraph

    overlay.setMarks(new Map());
    expect(dst.views[0].div.querySelector(".pt-rejected")).toBeNull();
    expect(dst.views[0].div.querySelector(".pt-flags")).toBeNull();
    overlay.setMarks(new Map([["p1-03-d79da3", "rejected"]]));
    overlay.setMode("off");
    expect(dst.views[0].div.querySelector(".pt-rejected")).toBeNull();
    expect(dst.views[0].div.querySelector(".pt-flags")).toBeNull();
  });

  it("chữ vừa sửa hiện ngay trên đoạn ở bên dịch, vẽ lại sau khi PDF.js vẽ lại trang, bỏ đi khi không còn chờ dựng lại", () => {
    const { src, dst, overlay } = setup();
    const page = dst.views[0].div;
    const shown = () => Array.from(page.querySelectorAll(".pt-previews > div")).map((el) => el.textContent);
    overlay.setPreviews(new Map([["p1-03-d79da3", "Chữ mới"]]));
    expect(shown()).toEqual(["Chữ mới"]);
    expect(src.views[0].div.querySelector(".pt-previews")).toBeNull();
    page.querySelector(".pt-previews")!.remove(); // what PDF.js does on a zoom change
    dst.fire("pagerendered", 1);
    expect(shown()).toEqual(["Chữ mới"]);
    overlay.setMode("off");
    expect(shown()).toEqual([]);
    overlay.setMode("split");
    overlay.setPreviews(new Map());
    expect(shown()).toEqual([]);
  });

  it("revealParagraph làm sáng đoạn ở hai bên và nháy sáng một lần rồi thôi; flashPage nháy viền trang", () => {
    vi.useFakeTimers();
    const { src, dst, overlay } = setup();
    const id = map().onPage(2)[0].id;
    expect(overlay.revealParagraph(id)).toBe(true);
    expect(src.views[1].div.querySelectorAll(".pt-active.pt-flash")).toHaveLength(1);
    expect(dst.views[1].div.querySelectorAll(".pt-active.pt-flash").length).toBeGreaterThan(0);
    vi.advanceTimersByTime(2000);
    expect(src.views[1].div.querySelector(".pt-flash")).toBeNull();
    expect(src.views[1].div.querySelectorAll(".pt-active")).toHaveLength(1);
    overlay.flashPage(2);
    expect(src.views[1].div.classList.contains("pt-page-flash")).toBe(true);
    expect(dst.views[1].div.classList.contains("pt-page-flash")).toBe(true);
    vi.advanceTimersByTime(2000);
    expect(src.views[1].div.classList.contains("pt-page-flash")).toBe(false);
    expect(overlay.revealParagraph("khong-co")).toBe(false);
    vi.useRealTimers();
  });

  it("clicks on a rotated page hit the right paragraph", () => {
    const { src } = setup(270);
    const [x, y] = rotateBox([0.3, 0.272, 0.3, 0.272], 270);
    click(src.views[0].div.querySelector(".textLayer")!, x * PAGE_W, y * PAGE_H);
    expect(src.views[0].div.querySelectorAll(".pt-active")).toHaveLength(1);
  });

  it("scrolls the other side to the counterpart when it is off screen, through the echo-safe path", () => {
    const { src, dst, overlay, scrolled } = setup();
    const p2 = map().onPage(2)[1];
    dst.pane.container.scrollTop = 0;
    overlay.activate(p2.id, ["src", "dst"], ["dst"]);
    expect(scrolled).toHaveLength(1);
    expect(scrolled[0].pane).toBe(dst.pane);
    expect(scrolled[0].top).toBeCloseTo(PAGE_H + GAP + p2.dst_boxes[0][1] * PAGE_H - 700 * 0.25, 3);
    // already visible on screen, so no scrolling
    overlay.activate("p1-03-d79da3", ["src", "dst"], ["dst"]);
    expect(scrolled).toHaveLength(1);
    expect(src.pane.container.scrollTop).toBe(0);
  });

  it("clearActive (Esc) turns off the cross highlight", () => {
    const { src, overlay } = setup();
    overlay.activate("p1-03-d79da3", ["src", "dst"]);
    overlay.clearActive();
    expect(src.views[0].div.querySelector(".pt-active")).toBeNull();
  });

  it("a user scroll asks to hide the toolbar, a programmatic one does not", () => {
    const { dst, overlay } = setup();
    const dismiss = vi.fn();
    overlay.onDismiss(dismiss);
    overlay.activate(map().onPage(2)[1].id, ["dst"], ["dst"]);
    dst.pane.container.dispatchEvent(new Event("scroll"));
    expect(dismiss).not.toHaveBeenCalled();
    const later = performance.now() + 1000;
    vi.spyOn(performance, "now").mockReturnValue(later);
    dst.pane.container.dispatchEvent(new Event("scroll"));
    expect(dismiss).toHaveBeenCalledTimes(1);
    vi.restoreAllMocks();
  });

  it("an empty or whitespace selection reports null", () => {
    const { src, overlay } = setup();
    const got: (PaneSelection | null)[] = [];
    overlay.onSelect((s) => got.push(s));
    const t = document.createTextNode("   ");
    src.views[0].div.querySelector(".textLayer")!.append(t);
    const range = document.createRange();
    range.setStart(t, 0);
    range.setEnd(t, 3);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    overlay.readSelection();
    window.getSelection()!.removeAllRanges();
    overlay.readSelection();
    expect(got).toEqual([null, null]);
  });

  it("a selection outside both panes reports null", () => {
    const { overlay } = setup();
    const got: (PaneSelection | null)[] = [];
    overlay.onSelect((s) => got.push(s));
    const p = document.createElement("p");
    p.textContent = "sidebar text";
    document.body.append(p);
    const range = document.createRange();
    range.selectNodeContents(p);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    overlay.readSelection();
    expect(got).toEqual([null]);
  });

  it("revealHighlight jumps to the highlight and flashes it", () => {
    vi.useFakeTimers();
    const { src, dst, overlay, scrolled } = setup();
    const h = hl({ page: 2, rects: [[0.5, 0.6, 0.8, 0.62]], paragraph_id: map().onPage(2)[1].id });
    overlay.setHighlights([h]);
    expect(overlay.revealHighlight(h)).toBe(true);
    expect(scrolled.map((s) => s.pane)).toEqual([src.pane, dst.pane]);
    expect(src.views[1].div.querySelectorAll(".pt-flash")).toHaveLength(1);
    vi.advanceTimersByTime(2000);
    expect(src.views[1].div.querySelectorAll(".pt-flash")).toHaveLength(0);
    vi.useRealTimers();
  });
});

describe("matching sentences on the other side", () => {
  const SRC = "First sentence here. Second sentence here.";
  const DST = "Câu thứ nhất đây. Câu thứ hai đây.";
  /** One paragraph of two sentences, a line each on both sides. */
  function book(rotation: Rotation = 0) {
    const s = setup(rotation);
    const para = {
      ...map().onPage(1)[0]!,
      id: "two",
      src_box: [0.1, 0.1, 0.9, 0.2],
      dst_boxes: [[0.1, 0.1, 0.9, 0.2]],
      src_text: SRC,
      dst_text: DST,
    };
    const reads = { src: 0, dst: 0 };
    const open = (side: "src" | "dst", text: string) => {
      const cut = text.indexOf(". ") + 2;
      const items = [text.slice(0, cut), text.slice(cut)].map((str, i) => ({
        str,
        transform: [10, 0, 0, 10, 100, 700 - i * 20],
        width: 300,
        height: 10,
      }));
      const viewport = {
        width: PAGE_W,
        height: PAGE_H,
        rotation,
        convertToViewportPoint: (x: number, y: number) => {
          const [u, v] = rotatePoint(x / PAGE_W, 1 - y / PAGE_H, rotation);
          return [u * PAGE_W, v * PAGE_H];
        },
      };
      const doc = {
        numPages: 2,
        getPage: async () => ({ getTextContent: async () => (reads[side]++, { items }), getViewport: () => viewport }),
      };
      (s[side].pane as unknown as { doc: unknown }).doc = doc;
    };
    open("src", SRC);
    open("dst", DST);
    const load = () => s.overlay.setMap(new ParagraphMap(parseParagraphMap({ version: 1, paragraphs: [para] })!));
    load();
    return { ...s, reads, open, load };
  }
  const second = (over: Partial<Highlight> = {}) =>
    hl({ paragraph_id: "two", side: "dst", text: "thứ hai", offset: DST.indexOf("thứ hai"), rects: [[0.2, 0.14, 0.4, 0.152]], ...over });
  const settle = () => new Promise((r) => setTimeout(r));

  it("lights only the matching sentence, without flashing the whole paragraph first", async () => {
    const { src, overlay } = book();
    overlay.setHighlights([second()]);
    expect(boxes(src.views[0].div, "pt-hl-soft")).toHaveLength(0);
    await settle();
    const [box, ...more] = boxes(src.views[0].div, "pt-hl-soft");
    expect(more).toHaveLength(0);
    [100 / PAGE_W, 112 / PAGE_H, 300 / PAGE_W, 10 / PAGE_H].forEach((v, i) => expect(box![i]).toBeCloseTo(v, 4));
  });

  it("reads a page once, however many highlights it has and however often it is redrawn", async () => {
    const { src, overlay, reads } = book();
    overlay.setHighlights([second(), second({ id: "h2", text: "hai", offset: DST.indexOf("hai") })]);
    await settle();
    for (let i = 0; i < 5; i++) src.fire("pagerendered", 1);
    expect(boxes(src.views[0].div, "pt-hl-soft")).toHaveLength(2);
    expect(reads).toEqual({ src: 1, dst: 0 });
  });

  it("reads nothing for a page without pixels", async () => {
    const { src, overlay, reads } = book();
    src.views[0].renderingState = 0;
    overlay.setHighlights([second()]);
    await settle();
    expect(reads.src).toBe(0);
  });

  it("a selection of repeated text lights the sentence it was made in", async () => {
    const { src, dst, overlay } = book();
    // "sentence" is in both sentences; the selection sits on the second line
    overlay.activate("two", ["dst"], [], { side: "src", page: 1, text: "sentence", rects: [[0.25, 0.14, 0.4, 0.152]] });
    await settle();
    const lit = boxes(dst.views[0].div, "pt-active");
    expect(lit).toHaveLength(1);
    expect(lit[0]![1]).toBeCloseTo(112 / PAGE_H, 4);
    expect(boxes(src.views[0].div, "pt-active")).toHaveLength(0);
  });

  it("falls back to the whole paragraph when the sentence is not on the page, and tries again in a new version of the PDF", async () => {
    const { src, overlay, open } = book();
    open("src", "Something else. Entirely.");
    overlay.setHighlights([second()]);
    await settle();
    expect(boxes(src.views[0].div, "pt-hl-soft")[0]![3]).toBeCloseTo(0.1, 4);
    open("src", SRC);
    src.fire("pagerendered", 1);
    await settle();
    expect(boxes(src.views[0].div, "pt-hl-soft")[0]![3]).toBeCloseTo(10 / PAGE_H, 4);
  });

  it("lights the whole paragraph when the selection runs into another paragraph", async () => {
    const { dst, overlay } = book();
    overlay.activate("two", ["dst"], [], {
      side: "src",
      page: 1,
      text: "sentence here. Next paragraph",
      rects: [[0.25, 0.14, 0.4, 0.152]],
    });
    await settle();
    expect(boxes(dst.views[0].div, "pt-active")[0]![3]).toBeCloseTo(0.1, 4);
  });

  it("lights the whole paragraph when the page text cannot be read", async () => {
    const { src, overlay } = book();
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    (src.pane as unknown as { doc: unknown }).doc = { numPages: 2, getPage: () => Promise.reject(new Error("broken page")) };
    overlay.setHighlights([second()]);
    await settle();
    expect(boxes(src.views[0].div, "pt-hl-soft")[0]![3]).toBeCloseTo(0.1, 4);
    expect(warn).toHaveBeenCalled();
    warn.mockRestore();
  });

  it("lights the whole paragraph for a highlight whose place in the paragraph is unknown", async () => {
    const { src, overlay } = book();
    overlay.setHighlights([second({ offset: -1 })]);
    await settle();
    expect(boxes(src.views[0].div, "pt-hl-soft")[0]![3]).toBeCloseTo(0.1, 4);
  });

  it("draws nothing for a selection dropped, or a highlight removed, while the page is being read", async () => {
    const { src, dst, overlay } = book();
    overlay.activate("two", ["dst"], [], { side: "src", page: 1, text: "Second", rects: [[0.2, 0.14, 0.3, 0.152]] });
    overlay.setHighlights([second()]);
    overlay.clearActive();
    overlay.setHighlights([]);
    await settle();
    expect(dst.views[0].div.querySelector(".pt-active")).toBeNull();
    expect(src.views[0].div.querySelector(".pt-hl-soft")).toBeNull();
  });

  it("a map replaced while the page is being read ends with the right sentence", async () => {
    const { src, overlay, load } = book();
    overlay.setHighlights([second()]);
    load();
    await settle();
    expect(boxes(src.views[0].div, "pt-hl-soft")).toHaveLength(1);
    expect(boxes(src.views[0].div, "pt-hl-soft")[0]![1]).toBeCloseTo(112 / PAGE_H, 4);
  });

  it("leaves the translation as it is while a rebuilt PDF is being opened, then lights the sentence", async () => {
    const { dst, overlay } = book();
    const release = overlay.holdTranslation();
    overlay.setHighlights([second({ side: "src", text: "Second", offset: SRC.indexOf("Second") })]);
    await settle();
    expect(boxes(dst.views[0].div, "pt-hl-soft")).toHaveLength(0);
    release();
    await settle();
    expect(boxes(dst.views[0].div, "pt-hl-soft")[0]![1]).toBeCloseTo(112 / PAGE_H, 4);
  });

  it("finds the sentence on a rotated page", async () => {
    const { src, overlay } = book(90);
    overlay.setHighlights([second()]);
    await settle();
    const lit = boxes(src.views[0].div, "pt-hl-soft");
    expect(lit).toHaveLength(1);
    const shown = rotateBox([100 / PAGE_W, 112 / PAGE_H, 400 / PAGE_W, 122 / PAGE_H], 90);
    const [x, y, w, h] = lit[0]!;
    [x, y, x! + w!, y! + h!].forEach((v, i) => expect(v).toBeCloseTo(shown[i]!, 4));
  });

  it("lights the whole paragraph while an edit not built yet covers it", async () => {
    const { dst, overlay } = book();
    overlay.setPreviews(new Map([["two", "Câu mới."]]));
    overlay.setHighlights([second({ side: "src", text: "Second", offset: SRC.indexOf("Second") })]);
    await settle();
    expect(boxes(dst.views[0].div, "pt-hl-soft")[0]![3]).toBeCloseTo(0.1, 4);
  });
});

describe("băng chưa dịch", () => {
  const bannerOf = (div: HTMLElement) => div.querySelector<HTMLElement>(":scope > .pt-banner");
  const info = (over: Partial<UntranslatedBanner> = {}): UntranslatedBanner => ({
    titleOf: () => "Chương 2",
    queued: () => false,
    onTranslate: vi.fn(),
    ...over,
  });

  it("không vẽ băng nào khi null (cả cuốn hay chưa có bản dịch)", () => {
    const { dst, overlay } = setup();
    overlay.setTranslatedPages(null, info());
    expect(dst.views.map((v) => bannerOf(v.div))).toEqual([null, null]);
  });

  it("vẽ băng đúng ở trang ngoài tập đã dịch, chỉ ở khung bản dịch, kèm tên chương", () => {
    const { src, dst, overlay } = setup();
    overlay.setTranslatedPages(fromRanges([[1, 1]]), info());
    expect(bannerOf(dst.views[0].div)).toBeNull();
    const banner = bannerOf(dst.views[1].div)!;
    expect(banner.querySelector(".pt-banner-title")!.textContent).toBe("Chương 2");
    expect(banner.querySelector(".pt-banner-text")!.textContent).toBe("Chương này chưa dịch");
    expect(banner.querySelector("button")!.textContent).toBe("Dịch chương này");
    expect(banner.classList.contains("pt-ui")).toBe(true);
    expect(src.views.map((v) => bannerOf(v.div))).toEqual([null, null]);
  });

  it("không có mục lục thì ghi Trang này chưa dịch; trang đang chờ thì ghi Đang chờ dịch", () => {
    const { dst, overlay } = setup();
    overlay.setTranslatedPages(fromRanges([[1, 1]]), info({ titleOf: () => null }));
    expect(bannerOf(dst.views[1].div)!.textContent).toContain("Trang này chưa dịch");
    expect(bannerOf(dst.views[1].div)!.querySelector(".pt-banner-title")!.textContent).toBe("Trang 2");
    expect(bannerOf(dst.views[1].div)!.querySelector("button")!.textContent).toBe("Dịch trang này");
    overlay.setTranslatedPages(fromRanges([[1, 1]]), info({ queued: (p) => p === 2 }));
    expect(bannerOf(dst.views[1].div)!.textContent).toContain("Đang chờ dịch");
    expect(bannerOf(dst.views[1].div)!.querySelector("button")).toBeNull(); // already in the pending translation run: the button is replaced by a status
  });

  it("nút gọi onTranslate đúng trang và không làm sáng đoạn nào", () => {
    const { dst, overlay } = setup();
    const onTranslate = vi.fn();
    overlay.setTranslatedPages(fromRanges([[1, 1]]), info({ onTranslate }));
    bannerOf(dst.views[1].div)!.querySelector("button")!.click();
    expect(onTranslate).toHaveBeenCalledWith(2);
    expect(overlay.getMode()).toBe("split");
  });

  it("bấm vào trang chưa dịch (không có đoạn trong bản đồ) không lỗi và không sáng gì", () => {
    const { dst, overlay } = setup();
    overlay.setTranslatedPages(fromRanges([[1, 1]]), info());
    const clicks: unknown[] = [];
    overlay.onParagraphClick((c) => clicks.push(c));
    const page = dst.views[1].div;
    expect(() => page.dispatchEvent(new MouseEvent("click", { bubbles: true, clientX: 100, clientY: 100 }))).not.toThrow();
    expect(page.querySelector(".pt-active")).toBeNull();
    expect(clicks.every((c) => c === null)).toBe(true);
  });

  it("đặt lại tập thì băng cũ bị bỏ; chế độ một khung không vẽ băng; vẽ lại khi trang dựng lại", () => {
    const { dst, overlay } = setup();
    overlay.setTranslatedPages(fromRanges([[1, 1]]), info());
    overlay.setTranslatedPages(fromRanges([[1, 2]]), info());
    expect(bannerOf(dst.views[1].div)).toBeNull();
    overlay.setTranslatedPages(fromRanges([[1, 1]]), info());
    bannerOf(dst.views[1].div)!.remove(); // PDF.js removes every foreign layer when it re-renders a page
    dst.fire("pagerendered", 2);
    expect(bannerOf(dst.views[1].div)).not.toBeNull();
    overlay.setMode("off");
    expect(bannerOf(dst.views[1].div)).toBeNull();
    overlay.setTranslatedPages(null);
    expect(dst.views.map((v) => bannerOf(v.div))).toEqual([null, null]);
  });
});
