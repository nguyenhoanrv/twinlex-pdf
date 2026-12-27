import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-fs", () => ({ stat: vi.fn(), readFile: vi.fn() }));
vi.mock("@tauri-apps/plugin-store", () => ({ load: vi.fn() }));

import {
  type CoverDeps,
  createCoverLoader,
  type FailedCovers,
  MAX_COVER_BYTES,
  MAX_WIDE_IMAGES,
  type PageSource,
  SOURCE_IDLE_MS,
  WIDE_WIDTH,
} from "./doc-cover";

afterEach(() => vi.useRealTimers());

function memoryFailed(): FailedCovers & { data: Map<string, number> } {
  const data = new Map<string, number>();
  return { data, get: async (pdf) => data.get(pdf) ?? null, set: async (pdf, mtime) => void data.set(pdf, mtime) };
}

type Mocked<F extends (...args: never[]) => unknown> = ReturnType<typeof vi.fn<F>>;
interface TestDeps extends CoverDeps {
  stat: Mocked<CoverDeps["stat"]>;
  read: Mocked<CoverDeps["read"]>;
  render: Mocked<PageSource["render"]>;
  open: Mocked<CoverDeps["open"]>;
  close: Mocked<PageSource["close"]>;
  failed: ReturnType<typeof memoryFailed>;
}

function deps(over: Partial<Pick<TestDeps, "stat" | "render" | "timeoutMs">> = {}): TestDeps {
  const render = over.render ?? vi.fn<PageSource["render"]>(async () => ({ url: "blob:cover", author: "Jacob Devlin" }));
  const close = vi.fn<PageSource["close"]>();
  return {
    stat: vi.fn<CoverDeps["stat"]>(async () => ({ size: 1000, mtime: 111 })),
    read: vi.fn<CoverDeps["read"]>(async () => new Uint8Array([1, 2, 3])),
    open: vi.fn<CoverDeps["open"]>(async () => ({ render, close })),
    close,
    failed: memoryFailed(),
    ...over,
    render,
  };
}

describe("bìa của thẻ tài liệu", () => {
  it("dựng một lần cho mỗi file, kèm tác giả", async () => {
    const d = deps();
    const loader = createCoverLoader(d);
    const [a, b] = await Promise.all([loader.load("/a.pdf"), loader.load("/a.pdf")]);
    expect(a).toEqual({ status: "ok", url: "blob:cover", author: "Jacob Devlin" });
    expect(b).toBe(a);
    expect(d.render).toHaveBeenCalledTimes(1);
    expect(loader.peek("/a.pdf")).toBe(a);
  });

  it("file lớn hơn 200 MB không được đọc", async () => {
    const d = deps({ stat: vi.fn<CoverDeps["stat"]>(async () => ({ size: MAX_COVER_BYTES + 1, mtime: 1 })) });
    expect(await createCoverLoader(d).load("/to.pdf")).toEqual({ status: "too_big" });
    expect(d.read).not.toHaveBeenCalled();
    expect(d.render).not.toHaveBeenCalled();
  });

  it("PDF lỗi: hiện ô chữ, nhớ theo mtime để lần mở app sau không thử lại; file đổi thì thử lại", async () => {
    const d = deps({ render: vi.fn<PageSource["render"]>(async () => Promise.reject(new Error("Invalid PDF structure"))) });
    expect(await createCoverLoader(d).load("/hong.pdf")).toEqual({ status: "failed" });
    expect(d.failed.data.get("/hong.pdf")).toBe(111);
    // next app launch (new renderer, same covers.json): the file is not read again
    const again = createCoverLoader(d);
    expect(await again.load("/hong.pdf")).toEqual({ status: "failed" });
    expect(d.read).toHaveBeenCalledTimes(1);
    // the file has changed
    d.stat.mockResolvedValue({ size: 1000, mtime: 222 });
    d.render.mockResolvedValue({ url: "blob:moi", author: null });
    expect(await createCoverLoader(d).load("/hong.pdf")).toEqual({ status: "ok", url: "blob:moi", author: null });
  });

  it("PDF làm PDF.js treo: quá hạn giờ thì hủy, bìa sau vẫn được dựng (không chặn màn)", async () => {
    vi.useFakeTimers();
    let aborted = false;
    const render = vi.fn<PageSource["render"]>((signal) => {
      if (render.mock.calls.length === 1) {
        signal.addEventListener("abort", () => (aborted = true));
        return new Promise<never>(() => undefined);
      }
      return Promise.resolve({ url: "blob:sau", author: null });
    });
    const d = deps({ render, timeoutMs: 5000 });
    const loader = createCoverLoader(d);
    const first = loader.load("/treo.pdf");
    const second = loader.load("/sau.pdf");
    await vi.advanceTimersByTimeAsync(5000);
    expect(await first).toEqual({ status: "failed" });
    expect(aborted).toBe(true);
    expect(await second).toEqual({ status: "ok", url: "blob:sau", author: null });
    expect(d.failed.data.get("/treo.pdf")).toBe(111);
  });

  it("không stat được (file mất) thì lỗi mà không nhớ", async () => {
    const d = deps({ stat: vi.fn<CoverDeps["stat"]>(async () => Promise.reject(new Error("No such file"))) });
    expect(await createCoverLoader(d).load("/mat.pdf")).toEqual({ status: "failed" });
    expect(d.failed.data.size).toBe(0);
  });

  it("nhiều trang của một file: đọc và phân tích một lần, đóng file khi hết việc", async () => {
    vi.useFakeTimers();
    const d = deps();
    const loader = createCoverLoader(d);
    await Promise.all([loader.load("/sach.pdf", 1), loader.load("/sach.pdf", 2), loader.load("/sach.pdf", 3)]);
    expect(d.read).toHaveBeenCalledTimes(1);
    expect(d.render).toHaveBeenCalledTimes(3);
    expect(d.close).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(SOURCE_IDLE_MS);
    expect(d.close).toHaveBeenCalledTimes(1);
  });

  it("chỉ giữ một số ảnh lớn, ảnh cũ nhất được giải phóng", async () => {
    const release = vi.fn();
    let n = 0;
    const d = deps({ render: vi.fn<PageSource["render"]>(async () => ({ url: `blob:${++n}`, author: null })) });
    const loader = createCoverLoader({ ...d, release });
    for (let page = 1; page <= MAX_WIDE_IMAGES + 1; page++) await loader.load("/sach.pdf", page, WIDE_WIDTH);
    expect(release.mock.calls).toEqual([["blob:1"]]);
    expect(loader.peek("/sach.pdf", 1, WIDE_WIDTH)).toBeUndefined();
    expect(loader.peek("/sach.pdf", 2, WIDE_WIDTH)).toBeDefined();
  });

  it("bản dịch bị ghi lại thì ảnh cũ bị bỏ, ảnh bản gốc còn", async () => {
    const d = deps();
    const loader = createCoverLoader(d);
    await loader.load("/a.pdf");
    await loader.load("/a-vi/a.vi.mono.pdf", 5, WIDE_WIDTH);
    loader.forgetTranslations?.();
    expect(loader.peek("/a.pdf")).toBeDefined();
    expect(loader.peek("/a-vi/a.vi.mono.pdf", 5, WIDE_WIDTH)).toBeUndefined();
    await loader.load("/a-vi/a.vi.mono.pdf", 5, WIDE_WIDTH);
    expect(d.render).toHaveBeenCalledTimes(3);
  });
});
