/// <reference types="node" />
import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { shortcutFor } from "../shell/shortcuts";
import { parseCsv, parseGlossary } from "./glossary-csv";
import { activeNode, flatten, loadOutline, type OutlineNode } from "./outline";
import { readingPage } from "./reading-page";

const key = (k: string, extra: Partial<KeyboardEvent> = {}) => ({
  key: k,
  metaKey: true,
  ctrlKey: false,
  shiftKey: false,
  altKey: false,
  ...extra,
});

describe("shortcuts", () => {
  it("maps the documented combinations", () => {
    expect(shortcutFor(key("o"))).toBe("open");
    expect(shortcutFor(key("f"))).toBe("find");
    expect(shortcutFor(key("g"))).toBe("findNext");
    expect(shortcutFor(key("G", { shiftKey: true }))).toBe("findPrev");
    expect(shortcutFor(key("="))).toBe("zoomIn");
    expect(shortcutFor(key("-"))).toBe("zoomOut");
    expect(shortcutFor(key("0"))).toBe("zoomFit");
  });
  it("ignores plain typing and unrelated combinations", () => {
    expect(shortcutFor(key("f", { metaKey: false }))).toBeNull();
    expect(shortcutFor(key("c"))).toBeNull();
    expect(shortcutFor(key("f", { altKey: true }))).toBeNull();
  });
});

describe("glossary csv", () => {
  it("parses quoted cells, embedded commas, quotes and newlines", () => {
    expect(parseCsv('a,"b,c","d ""e"""\n"x\ny",z,\n')).toEqual([
      ["a", "b,c", 'd "e"'],
      ["x\ny", "z", ""],
    ]);
  });
  it("reads the columns the core writes and skips the header", () => {
    const rows = parseGlossary('﻿source,target,tgt_lng\nattention,chú ý,vi\n"multi-head attention","chú ý đa đầu",vi\r\n');
    expect(rows).toEqual([
      { source: "attention", target: "chú ý" },
      { source: "multi-head attention", target: "chú ý đa đầu" },
    ]);
  });
  it("returns no rows for an empty file", () => {
    expect(parseGlossary("")).toEqual([]);
  });
});

describe("outline", () => {
  const tree: OutlineNode[] = [
    { title: "1", page: 1, children: [{ title: "1.1", page: 2, children: [] }] },
    { title: "2", page: 4, children: [] },
    { title: "link", page: null, children: [] },
  ];
  it("highlights the last section that starts at or before the current page", () => {
    expect(activeNode(tree, 1)?.title).toBe("1");
    expect(activeNode(tree, 3)?.title).toBe("1.1");
    expect(activeNode(tree, 9)?.title).toBe("2");
    expect(flatten(tree)).toHaveLength(4);
  });
  it("is null before the first section", () => {
    expect(activeNode([{ title: "x", page: 5, children: [] }], 2)).toBeNull();
  });
});

// A translation of the Attention paper kept in samples/ (gitignored, dev machine only): runs there, skipped in CI and clones.
const attention = new URL("../../../../samples/cost-runs/base-att/attention-is-all-you-need.vi.mono.pdf", import.meta.url);
describe.skipIf(!existsSync(attention))("outline of the translated Attention paper", () => {
  it("resolves all 22 entries to pages of the same document", async () => {
    const pdfjs = await import("pdfjs-dist/legacy/build/pdf.mjs");
    const doc = await pdfjs.getDocument({ data: new Uint8Array(readFileSync(attention)), useWorkerFetch: false }).promise;
    const nodes = await loadOutline(doc);
    const all = flatten(nodes);
    expect(all).toHaveLength(22);
    expect(all.every((n) => n.page !== null && n.page >= 1 && n.page <= doc.numPages)).toBe(true);
    // page order does not decrease along document order
    const pages = all.map((n) => n.page as number);
    expect(pages).toEqual([...pages].sort((a, b) => a - b));
    console.log(all.map((n) => `${n.page}: ${n.title}`).join("\n"));
  });
});

import { isValidPages } from "../state/controller";

describe("page range validation", () => {
  it("accepts the pdf2zh_next syntax", () => {
    for (const ok of ["1", "1-3", "1,2,5-8", " 1 - 3 , 7 "]) expect(isValidPages(ok), ok).toBe(true);
  });
  it("rejects anything else", () => {
    for (const bad of ["Aa", "1-", "-3", "1,,2", "1-2-3", "a-b"]) expect(isValidPages(bad), bad).toBe(false);
  });
});

describe("glossary csv: dấu phân tách", () => {
  it("chỉ tách theo dấu phẩy, không đoán dấu khác", () => {
    expect(parseCsv("a;b|c\td,e\n")).toEqual([["a;b|c\td", "e"]]);
  });

  it("file sửa tay lẫn các kiểu xuống dòng (\\r\\n, \\n, \\r) vẫn tách đúng từng dòng", () => {
    expect(parseCsv("source,target\r\na,b\nc,d\re,f\r\n")).toEqual([
      ["source", "target"],
      ["a", "b"],
      ["c", "d"],
      ["e", "f"],
    ]);
  });
  it("bỏ dòng mà mọi ô đều trống", () => {
    expect(parseCsv("a,b\n,\n  , \nc,d\n")).toEqual([
      ["a", "b"],
      ["c", "d"],
    ]);
  });
});

describe("readingPage", () => {
  it("scrolled to the end counts as the last page, otherwise PDF.js's current page", () => {
    expect(readingPage(2, 3, true)).toBe(3);
    expect(readingPage(2, 3, false)).toBe(2);
    expect(readingPage(0, 0, true)).toBe(0);
  });
});
