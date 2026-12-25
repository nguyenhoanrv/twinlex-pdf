import { GlobalWorkerOptions, getDocument, type PDFDocumentLoadingTask, type PDFDocumentProxy } from "pdfjs-dist";
import {
  EventBus,
  GenericL10n,
  LinkTarget,
  PDFFindController,
  PDFLinkService,
  PDFPageView,
  PDFViewer,
} from "pdfjs-dist/web/pdf_viewer.mjs";
import { PDFJS_ASSETS } from "./pdfjs-assets";
import "pdfjs-dist/web/pdf_viewer.css";
import "./pdf-layer.css";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { releaseTextLayerOnDestroy } from "./release-text-layer";
import { holdRenderingWhileFlinging } from "./render-throttle";

GlobalWorkerOptions.workerSrc = workerUrl;
releaseTextLayerOnDestroy(PDFPageView);

export interface PdfPane {
  container: HTMLDivElement;
  viewer: PDFViewer;
  eventBus: EventBus;
  linkService: PDFLinkService;
  findController: PDFFindController;
  doc: PDFDocumentProxy | null;
  task: PDFDocumentLoadingTask | null;
  /** Open a PDF from bytes; resolves once the page boxes are built and zoom is applied. */
  load(data: Uint8Array, scale?: string): Promise<PDFDocumentProxy>;
  /** Like `load`, for a newer version of the open document: the open one stays in place until the new one has been read, then
   *  `beforeSwap` runs and the pages are exchanged. */
  replace(data: Uint8Array, scale: string, beforeSwap: () => void): Promise<PDFDocumentProxy>;
  /** Resolves once every page in view is drawn, or after `timeoutMs`. */
  drawn(timeoutMs: number): Promise<void>;
  close(): Promise<void>;
}

/**
 * Create a PDF.js pane in `container`. The container must have `position: absolute` and `overflow: auto`
 * (PDFViewer measures size and scroll position from this very element).
 */
export function createPane(container: HTMLDivElement): PdfPane {
  const viewerEl = document.createElement("div");
  viewerEl.className = "pdfViewer";
  container.replaceChildren(viewerEl);

  const eventBus = new EventBus();
  // External links must carry target="_blank": Tauri's opener plugin only intercepts this kind of link to open it in the system's
  // default browser. Without a target, the webview would navigate inside the app itself.
  const linkService = new PDFLinkService({ eventBus, externalLinkTarget: LinkTarget.BLANK });
  const findController = new PDFFindController({ linkService, eventBus });
  const viewer = new PDFViewer({ container, viewer: viewerEl, eventBus, linkService, findController, l10n: new GenericL10n("vi") });
  linkService.setViewer(viewer);
  // Progressive page loading (styles in pdf-layer.css): a rendered page gets data-pt-ready to stop shimmering and fade in. PDF.js keeps the
  // page div when re-rendering (zoom change), so the marker is set only once per page.
  eventBus.on("pagerendered", ({ pageNumber }: { pageNumber: number }) => {
    viewer.getPageView(pageNumber - 1)?.div?.setAttribute("data-pt-ready", "");
  });
  // pdf.js only frees memory when idle if the embedder wires up onIdle (pdf.js's own viewer.html does the same).
  (viewer.renderingQueue as unknown as { onIdle: () => void }).onIdle = () => {
    viewer.cleanup();
    void pane.doc?.cleanup();
  };
  holdRenderingWhileFlinging(container, viewer.renderingQueue as unknown as Parameters<typeof holdRenderingWhileFlinging>[1]);

  /** Hands `doc` to PDF.js and applies the zoom once its page boxes exist. */
  const show = async (doc: PDFDocumentProxy, scale: string, beforeScale?: () => void) => {
    const ready = new Promise<void>((resolve) => eventBus.on("pagesinit", () => resolve(), { once: true }));
    viewer.setDocument(doc);
    linkService.setDocument(doc, null);
    await ready;
    beforeScale?.();
    viewer.currentScaleValue = scale;
    pane.doc = doc;
  };

  const pane: PdfPane = {
    container,
    viewer,
    eventBus,
    linkService,
    findController,
    doc: null,
    task: null,
    async load(data, scale = "page-width") {
      await pane.close();
      // Placeholder while PDF.js is still reading the file. PDF.js only clears viewerEl's content when replacing an open document; for the
      // first document (and every open after close()) the pages are appended after the placeholder: the placeholder must remove itself,
      // otherwise it stays behind as two blank pages at the start of the document.
      const skeletons = Array.from({ length: 2 }, () => {
        const el = document.createElement("div");
        el.className = "pt-skeleton";
        el.setAttribute("aria-hidden", "true");
        return el;
      });
      viewerEl.replaceChildren(...skeletons);
      container.setAttribute("aria-busy", "true");
      const settle = () => {
        for (const el of skeletons) el.remove();
        container.removeAttribute("aria-busy");
      };
      try {
        pane.task = getDocument({ data, ...PDFJS_ASSETS });
        const doc = await pane.task.promise;
        // remove the placeholder before applying the scale: PDF.js scrolls to the current page using the position measured at apply time, so a leftover placeholder offsets it
        await show(doc, scale, settle);
        return doc;
      } finally {
        settle();
      }
    },
    async replace(data, scale, beforeSwap) {
      const task = getDocument({ data, ...PDFJS_ASSETS });
      const doc = await task.promise;
      const old = pane.task;
      beforeSwap();
      pane.task = task;
      await show(doc, scale);
      await old?.destroy();
      return doc;
    },
    drawn(timeoutMs) {
      return new Promise((resolve) => {
        const inView = () => {
          const { top, bottom } = container.getBoundingClientRect();
          return Array.from(viewerEl.querySelectorAll<HTMLElement>(":scope > .page")).filter((el) => {
            const at = el.getBoundingClientRect();
            return at.bottom > top && at.top < bottom;
          });
        };
        const done = () => {
          clearTimeout(timer);
          eventBus.off("pagerendered", check);
          resolve();
        };
        const check = () => {
          if (inView().every((el) => el.hasAttribute("data-pt-ready"))) done();
        };
        const timer = setTimeout(done, timeoutMs);
        eventBus.on("pagerendered", check);
        check();
      });
    },
    async close() {
      if (!pane.doc) return;
      viewer.setDocument(null);
      linkService.setDocument(null, null);
      await pane.task?.destroy();
      pane.doc = null;
      pane.task = null;
    },
  };
  return pane;
}
