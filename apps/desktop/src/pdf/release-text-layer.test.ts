// @vitest-environment happy-dom

import * as pdfjsLib from "pdfjs-dist";
import type { PDFPageView as PageViewType } from "pdfjs-dist/web/pdf_viewer.mjs";
import { describe, expect, it } from "vitest";
import { releaseTextLayerOnDestroy } from "./release-text-layer";

// pdf_viewer.mjs reads the core library from globalThis, which the app gets by importing pdfjs-dist first (viewer.ts)
(globalThis as unknown as { pdfjsLib?: unknown }).pdfjsLib ??= pdfjsLib;
const { EventBus, PDFPageView } = await import("pdfjs-dist/web/pdf_viewer.mjs");

interface Highlighter {
  textDivs: HTMLElement[] | null;
  textContentItemsStr: string[] | null;
  setTextMapping(divs: HTMLElement[], texts: string[]): void;
}

/** A real pdf.js page view, as PDFViewer builds it (no PDF page attached: destroy() only resets the DOM). */
function realPageView(): PageViewType & { _textHighlighter: Highlighter } {
  const container = document.createElement("div");
  const viewport = {
    width: 100,
    height: 100,
    rotation: 0,
    scale: 1,
    rawDims: { pageWidth: 100, pageHeight: 100, pageX: 0, pageY: 0 },
    clone: () => viewport,
  };
  return new PDFPageView({ container, eventBus: new EventBus(), id: 1, scale: 1, defaultViewport: viewport as never }) as never;
}

function withTextLayer(view: { _textHighlighter: Highlighter }): Highlighter {
  const highlighter = view._textHighlighter;
  highlighter.setTextMapping([document.createElement("span")], ["chữ"]);
  return highlighter;
}

describe("trả bộ nhớ lớp chữ khi PDF.js bỏ một trang khỏi bộ đệm", () => {
  // Runs before the release is installed: when this starts failing, pdf.js frees the spans itself and the release can be removed.
  it("pdf.js (chưa vá) vẫn giữ các span của lớp chữ sau destroy()", () => {
    const view = realPageView();
    const highlighter = withTextLayer(view);
    view.destroy();
    expect(highlighter.textDivs).toHaveLength(1);
  });

  it("sau khi vá, destroy() của trang pdf.js thật bỏ các span và chuỗi chữ", () => {
    releaseTextLayerOnDestroy(PDFPageView);
    const view = realPageView();
    const highlighter = withTextLayer(view);
    view.destroy();
    expect(highlighter.textDivs).toBeNull();
    expect(highlighter.textContentItemsStr).toBeNull();
    // the same page drawn again gets its new spans as usual
    highlighter.setTextMapping([document.createElement("span")], ["mới"]);
    expect(highlighter.textContentItemsStr).toEqual(["mới"]);
  });

  it("trang chưa từng có lớp chữ: destroy() không tạo TextHighlighter", () => {
    releaseTextLayerOnDestroy(PDFPageView);
    const view = realPageView();
    view.destroy();
    expect(Object.getOwnPropertyDescriptor(view, "_textHighlighter")).toBeUndefined();
  });

  it("vá nhiều lần chỉ bọc destroy() một lần, destroy() gốc vẫn chạy", () => {
    let calls = 0;
    class View {
      destroy() {
        calls++;
      }
    }
    releaseTextLayerOnDestroy(View);
    const once = View.prototype.destroy;
    releaseTextLayerOnDestroy(View);
    expect(View.prototype.destroy).toBe(once);
    new View().destroy();
    expect(calls).toBe(1);
  });
});
