// Japanese PDFs use non-embedded fonts and Adobe CMaps: pdf.js only extracts text when `cMapUrl` is set. This test runs the REAL pdf.js (legacy build for Node) with and without
// the `PDFJS_ASSETS` options, to prove the constant actually matters rather than every case passing anyway.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { getDocument } from "pdfjs-dist/legacy/build/pdf.mjs";
import { describe, expect, it } from "vitest";
import { PDFJS_ASSETS } from "./pdfjs-assets";

const FIXTURE = new URL("./fixtures/cjk-cmap.pdf", import.meta.url);
const cmapDir = createRequire(import.meta.url)
  .resolve("pdfjs-dist/package.json")
  .replace("package.json", "cmaps/");

async function textOf(options: Record<string, unknown>): Promise<string> {
  const doc = await getDocument({ data: new Uint8Array(readFileSync(FIXTURE)), useWorkerFetch: false, verbosity: 0, ...options }).promise;
  const page = await doc.getPage(1);
  const content = await page.getTextContent();
  return content.items.map((i) => ("str" in i ? i.str : "")).join("");
}

describe("PDF tiếng Nhật dùng CMap Adobe", () => {
  it("đọc đúng chữ Nhật khi có cMapUrl", async () => {
    expect(await textOf({ cMapUrl: cmapDir, cMapPacked: true })).toBe("日本語のテスト");
  });
  it("không có cMapUrl thì không ra chữ Nhật (hằng số có ý nghĩa)", async () => {
    expect(await textOf({})).not.toBe("日本語のテスト");
  });
  it("hằng số chung trỏ vào thư mục dist/pdfjs và kết thúc bằng '/'", () => {
    expect(PDFJS_ASSETS.cMapPacked).toBe(true);
    for (const key of ["cMapUrl", "standardFontDataUrl", "wasmUrl", "iccUrl"] as const) {
      expect(PDFJS_ASSETS[key]).toMatch(/pdfjs\/[a-z_]+\/$/);
    }
  });
});
