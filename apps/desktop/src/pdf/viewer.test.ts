// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";

/**
 * Fake PDF.js that keeps exactly the behavior of the real PDFViewer the bug depends on: setDocument only clears the page container
 * when replacing an open document; for the first document the pages are appended after whatever is already there, then "pagesinit" fires.
 */
const pdfjs = vi.hoisted(() => {
  type Handler = (event: unknown) => void;
  class EventBus {
    private handlers = new Map<string, { fn: Handler; once: boolean }[]>();
    on(name: string, fn: Handler, opts?: { once?: boolean }) {
      this.handlers.set(name, [...(this.handlers.get(name) ?? []), { fn, once: !!opts?.once }]);
    }
    dispatch(name: string, event: unknown = {}) {
      const list = this.handlers.get(name) ?? [];
      this.handlers.set(
        name,
        list.filter((h) => !h.once),
      );
      for (const h of list) h.fn(event);
    }
  }
  class PDFViewer {
    viewer: HTMLElement;
    eventBus: EventBus;
    pdfDocument: { numPages: number } | null = null;
    currentScaleValue = "auto";
    renderingQueue = { renderHighestPriority() {} };
    constructor(opts: { viewer: HTMLElement; eventBus: EventBus }) {
      this.viewer = opts.viewer;
      this.eventBus = opts.eventBus;
    }
    setDocument(doc: { numPages: number } | null) {
      if (this.pdfDocument) this.viewer.textContent = "";
      this.pdfDocument = doc;
      if (!doc) return;
      queueMicrotask(() => {
        for (let i = 1; i <= doc.numPages; i++) {
          const div = document.createElement("div");
          div.className = "page";
          div.dataset.pageNumber = String(i);
          this.viewer.append(div);
        }
        this.eventBus.dispatch("pagesinit");
      });
    }
    getPageView() {
      return null;
    }
    cleanup() {}
  }
  class Noop {
    setViewer() {}
    setDocument() {}
  }
  const state = { fail: false, whileReading: [] as string[] };
  const getDocument = vi.fn(() => {
    state.whileReading = [...document.querySelectorAll(".pdfViewer > *")].map((el) => el.className);
    return {
      promise: state.fail ? Promise.reject(new Error("PDF hỏng")) : Promise.resolve({ numPages: 3, cleanup: () => undefined }),
      destroy: async () => undefined,
    };
  });
  return { EventBus, PDFViewer, Noop, getDocument, state };
});

vi.mock("pdfjs-dist", () => ({ getDocument: pdfjs.getDocument, GlobalWorkerOptions: {} }));
vi.mock("pdfjs-dist/web/pdf_viewer.mjs", () => ({
  EventBus: pdfjs.EventBus,
  GenericL10n: class {},
  LinkTarget: { BLANK: 2 },
  PDFFindController: class {},
  PDFLinkService: pdfjs.Noop,
  PDFPageView: class {
    destroy() {}
  },
  PDFViewer: pdfjs.PDFViewer,
}));
vi.mock("pdfjs-dist/build/pdf.worker.min.mjs?url", () => ({ default: "worker.js" }));

const { createPane } = await import("./viewer");

afterEach(() => {
  pdfjs.state.fail = false;
  document.body.replaceChildren();
});

function mount() {
  const container = document.createElement("div");
  document.body.append(container);
  return { container, pane: createPane(container) };
}

const children = (container: HTMLElement) => [...container.querySelector(".pdfViewer")!.children].map((el) => el.className);

describe("khung PDF: khung chờ lúc tải", () => {
  it("hiện khung chờ lúc đang đọc file, gỡ hết khi các trang đã dựng: trang 1 là phần tử đầu tiên", async () => {
    const { container, pane } = mount();
    await pane.load(new Uint8Array([1]));
    expect(pdfjs.state.whileReading).toEqual(["pt-skeleton", "pt-skeleton"]);
    expect(children(container)).toEqual(["page", "page", "page"]);
    expect(container.querySelector<HTMLElement>(".pdfViewer > *")!.dataset.pageNumber).toBe("1");
    expect(container.hasAttribute("aria-busy")).toBe(false);
  });

  it("mở tài liệu khác sau tài liệu đầu cũng không còn khung chờ", async () => {
    const { container, pane } = mount();
    await pane.load(new Uint8Array([1]));
    await pane.load(new Uint8Array([2]));
    expect(children(container)).toEqual(["page", "page", "page"]);
  });

  it("file hỏng: gỡ khung chờ và trạng thái bận, lỗi vẫn tới bên gọi", async () => {
    pdfjs.state.fail = true;
    const { container, pane } = mount();
    await expect(pane.load(new Uint8Array([1]))).rejects.toThrow("PDF hỏng");
    expect(container.querySelector(".pt-skeleton")).toBeNull();
    expect(container.hasAttribute("aria-busy")).toBe(false);
  });
});

describe("khung PDF: mở bản mới của cùng file", () => {
  it("giữ trang cũ tới khi đọc xong file mới, báo ngay trước khi thay", async () => {
    const { container, pane } = mount();
    await pane.load(new Uint8Array([1]), "page-width");
    const old = container.querySelector(".page");
    let before: Element | null = null;
    await pane.replace(new Uint8Array([2]), "page-width", () => {
      before = container.querySelector(".page");
    });
    expect(pdfjs.state.whileReading).toEqual(["page", "page", "page"]);
    expect(before).toBe(old);
    expect(container.querySelector(".page")).not.toBe(old);
    expect(children(container)).toEqual(["page", "page", "page"]);
  });

  it("file mới hỏng: trang cũ vẫn ở đó", async () => {
    const { container, pane } = mount();
    await pane.load(new Uint8Array([1]));
    const doc = pane.doc;
    pdfjs.state.fail = true;
    await expect(pane.replace(new Uint8Array([2]), "page-width", () => undefined)).rejects.toThrow("PDF hỏng");
    expect(pane.doc).toBe(doc);
    expect(children(container)).toEqual(["page", "page", "page"]);
  });
});
