import type { PDFDocumentProxy } from "pdfjs-dist";
import { describe, expect, it, vi } from "vitest";
import { createThumbLoader } from "./page-thumbs";

const doc = (fp: string) => ({ fingerprints: [fp] }) as unknown as PDFDocumentProxy;

describe("ảnh thu nhỏ của trang", () => {
  it("dựng lần lượt, mỗi trang một lần; trang lỗi nhớ là null, không thử lại", async () => {
    let running = 0;
    let peak = 0;
    const render = vi.fn(async (_d: PDFDocumentProxy, page: number) => {
      running++;
      peak = Math.max(peak, running);
      await new Promise((r) => setTimeout(r, 1));
      running--;
      if (page === 2) throw new Error("hỏng");
      return `blob:${page}`;
    });
    const loader = createThumbLoader({ render, revoke: vi.fn() });
    const d = doc("a");
    const all = await Promise.all([loader.load(d, 1), loader.load(d, 1), loader.load(d, 2), loader.load(d, 3)]);
    expect(all).toEqual(["blob:1", "blob:1", null, "blob:3"]);
    expect(peak).toBe(1);
    expect(await loader.load(d, 2)).toBeNull();
    expect(render).toHaveBeenCalledTimes(3);
    expect(loader.peek(d, 3)).toBe("blob:3");
    expect(loader.peek(doc("b"), 3)).toBeUndefined();
  });

  it("trang treo bị hủy khi quá hạn giờ, trang sau vẫn dựng", async () => {
    const render = vi.fn((_d: PDFDocumentProxy, page: number, signal: AbortSignal) =>
      page === 1
        ? new Promise<string>((_, reject) => signal.addEventListener("abort", () => reject(new Error("hủy"))))
        : Promise.resolve("blob:2"),
    );
    const loader = createThumbLoader({ render, revoke: vi.fn(), timeoutMs: 5 });
    const d = doc("a");
    expect(await Promise.all([loader.load(d, 1), loader.load(d, 2)])).toEqual([null, "blob:2"]);
    expect(render.mock.calls[0][2].aborted).toBe(true);
  });

  it("giữ tối đa max ảnh, bỏ ảnh dùng lâu nhất và thu hồi URL của nó", async () => {
    const revoke = vi.fn();
    const loader = createThumbLoader({ render: async (_d, p) => `blob:${p}`, revoke, max: 2 });
    const d = doc("a");
    await loader.load(d, 1);
    await loader.load(d, 2);
    await loader.load(d, 1); // page 1 was just reused
    await loader.load(d, 3);
    expect(revoke).toHaveBeenCalledWith("blob:2");
    expect(loader.peek(d, 2)).toBeUndefined();
    expect(loader.peek(d, 1)).toBe("blob:1");
  });
});
