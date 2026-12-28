// @vitest-environment happy-dom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PendingUpdate, UpdateStorage } from "./update-storage";
import { type UpdateDeps, type UpdateHandle, type UpdateServices, useAppUpdate } from "./use-app-update";

beforeEach(() => void vi.spyOn(console, "warn").mockImplementation(() => undefined));
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

/** Like the plugin's `Update`: the downloaded package lives on this object, and installing without it throws. */
function fake(calls: string[] = [], overrides: Partial<UpdateHandle> = {}): UpdateHandle {
  let bytes = false;
  return {
    version: "0.2.0",
    date: "2026-12-01T00:00:00Z",
    body: "- Mới",
    cached: async () => bytes,
    download: vi.fn(async (onEvent) => {
      calls.push("download");
      onEvent?.({ event: "Started", data: { contentLength: 100 } });
      onEvent?.({ event: "Progress", data: { chunkLength: 40 } });
      onEvent?.({ event: "Finished" });
      bytes = true;
    }),
    install: vi.fn(async () => {
      if (!bytes) throw new Error("Update.install called before Update.download");
      calls.push("install");
    }),
    close: vi.fn(async () => undefined),
    ...overrides,
  };
}

function memory(pending: PendingUpdate | null = null) {
  const data = { announced: null as string | null, pending };
  const storage: UpdateStorage = {
    announced: async () => data.announced,
    setAnnounced: async (v) => void (data.announced = v),
    setPending: async (p) => void (data.pending = p),
    clearPending: async () => void (data.pending = null),
    takePending: async () => {
      const p = data.pending;
      data.pending = null;
      return p;
    },
  };
  return { data, storage };
}

function setup(check: UpdateServices["check"], extra: Partial<UpdateDeps> = {}, svc: Partial<UpdateServices> = {}, calls: string[] = []) {
  const mem = memory();
  const services: UpdateServices = {
    check,
    support: async () => "supported",
    relaunch: vi.fn(async () => void calls.push("relaunch")),
    clearDownloads: vi.fn(async () => undefined),
    focus: vi.fn(async () => undefined),
    currentVersion: async () => "0.1.0",
    storage: mem.storage,
    ...svc,
  };
  const onNews = vi.fn();
  const initialProps: UpdateDeps = { busy: false, flush: async () => undefined, onNews, services, startupDelayMs: null, ...extra };
  const hook = renderHook((props: UpdateDeps) => useAppUpdate(props), { initialProps });
  return { ...hook, onNews, services, data: mem.data, setBusy: (busy: boolean) => hook.rerender({ ...initialProps, busy }) };
}

const kinds = (onNews: ReturnType<typeof vi.fn>) => onNews.mock.calls.map(([n]) => n.kind);

describe("gói đã tải từ lần mở trước", () => {
  it("mở lại app: vào thẳng Khởi động lại để cập nhật, không tải lại", async () => {
    const calls: string[] = [];
    // the package is on disk: installing needs no download in this run
    const handle = fake(calls, { cached: async () => true, install: vi.fn(async () => void calls.push("install")) });
    const { result, onNews } = setup(async () => handle);
    await act(() => result.current.check({ silent: true }));
    expect(result.current.state).toMatchObject({ kind: "ready", version: "0.2.0" });
    expect(kinds(onNews)).toEqual(["ready"]);
    await act(() => result.current.restart());
    expect(calls).toEqual(["install"]); // `relaunch` records into the list of `setup`
    expect(handle.download).not.toHaveBeenCalled();
  });

  it("gói đã lưu mất hoặc hỏng lúc cài: Thử lại tải lại, không kẹt ở bước cài", async () => {
    let saved = true;
    const handle = fake([], {
      cached: async () => saved,
      install: vi.fn(async () => {
        saved = false;
        throw new Error("Không đọc được gói cập nhật đã tải");
      }),
    });
    const { result, data } = setup(async () => handle);
    await act(() => result.current.check({ silent: true }));
    await act(() => result.current.restart());
    expect(result.current.state).toMatchObject({ kind: "error", step: "download" });
    expect(data.pending).toBeNull();
    await act(() => result.current.retry());
    expect(handle.download).toHaveBeenCalledOnce();
    expect(result.current.state).toMatchObject({ kind: "ready" });
  });

  it("không có bản mới hơn thì xóa gói cũ", async () => {
    const { result, services } = setup(async () => null);
    await act(() => result.current.check({ silent: true }));
    expect(services.clearDownloads).toHaveBeenCalledOnce();
  });
});

describe("kiểm tra bản mới", () => {
  it("bấm tay thấy bản mới: mở hộp thoại, không tự tải", async () => {
    const handle = fake();
    const { result } = setup(async () => handle);
    await act(() => result.current.check());
    expect(result.current.state).toMatchObject({ kind: "available", version: "0.2.0", notes: "- Mới" });
    expect(result.current.currentVersion).toBe("0.1.0");
    expect(result.current.dialogOpen).toBe(true);
    expect(handle.download).not.toHaveBeenCalled();
  });

  it("kiểm ngầm: báo mỗi phiên bản một lần, không mở hộp thoại", async () => {
    const { result, onNews } = setup(async () => fake());
    await act(() => result.current.check({ silent: true }));
    await act(() => result.current.check({ silent: true }));
    expect(onNews).toHaveBeenCalledTimes(1);
    expect(onNews).toHaveBeenCalledWith({ kind: "available", version: "0.2.0" }, expect.anything());
    expect(result.current.dialogOpen).toBe(false);
    expect(result.current.state.kind).toBe("available");
  });

  it("tự kiểm sau khi mở app, rồi định kỳ", async () => {
    vi.useFakeTimers();
    const check = vi.fn(async () => null);
    setup(check, { startupDelayMs: 10, intervalMs: 1000 });
    await act(() => vi.advanceTimersByTimeAsync(20));
    expect(check).toHaveBeenCalledTimes(1);
    await act(() => vi.advanceTimersByTimeAsync(1000));
    expect(check).toHaveBeenCalledTimes(2);
  });

  it("từ menu: hộp thoại mở ngay và hiện cả kết quả đã là bản mới nhất", async () => {
    let answer: (v: null) => void = () => undefined;
    const { result } = setup(() => new Promise<null>((r) => (answer = r)));
    let done: Promise<void> = Promise.resolve();
    await act(async () => void (done = result.current.check({ dialog: true })));
    expect(result.current.dialogOpen).toBe(true);
    expect(result.current.state.kind).toBe("checking");
    await act(async () => {
      answer(null);
      await done;
    });
    expect(result.current.state).toEqual({ kind: "upToDate" });
  });

  it("bấm tay trong lúc đang kiểm ngầm: dùng chung lượt kiểm và vẫn hiện kết quả", async () => {
    let answer: (v: UpdateHandle) => void = () => undefined;
    const check = vi.fn(() => new Promise<UpdateHandle>((r) => (answer = r)));
    const { result } = setup(check);
    await act(async () => void result.current.check({ silent: true }));
    let done: Promise<void> = Promise.resolve();
    await act(async () => void (done = result.current.check()));
    await act(async () => {
      answer(fake());
      await done;
    });
    expect(check).toHaveBeenCalledTimes(1);
    expect(result.current.dialogOpen).toBe(true);
  });

  it("lỗi mạng: bấm tay thì báo; kiểm ngầm thì im và giữ bản mới đã thấy", async () => {
    const check = vi
      .fn<UpdateServices["check"]>()
      .mockResolvedValueOnce(fake())
      .mockRejectedValue(new Error("error sending request for url"));
    const { result } = setup(check);
    await act(() => result.current.check({ silent: true }));
    await act(() => result.current.check({ silent: true }));
    expect(result.current.state.kind).toBe("available");
    await act(() => result.current.check());
    expect(result.current.state).toMatchObject({ kind: "error", step: "check", message: expect.stringContaining("kiểm tra mạng") });
  });

  it("bản cài không tự cập nhật: không gọi check, bấm tay thì nói rõ lý do, kiểm ngầm thì im", async () => {
    const check = vi.fn(async () => null);
    const { result } = setup(check, {}, { support: async () => "moveToApplications" });
    await act(() => result.current.check({ silent: true }));
    expect(result.current.state).toEqual({ kind: "idle" });
    await act(() => result.current.check());
    expect(result.current.state).toEqual({ kind: "unsupported", reason: "moveToApplications" });
    expect(check).not.toHaveBeenCalled();
  });

  it("manifest không có gói cho loại cài này: báo không tự cập nhật, không hiện lỗi thô", async () => {
    const error = new Error('None of the fallback platforms `["linux-x86_64-deb"]` were found in the response `platforms` object');
    const { result } = setup(async () => Promise.reject(error));
    await act(() => result.current.check());
    expect(result.current.state).toEqual({ kind: "unsupported", reason: "notSelfUpdating" });
  });
});

describe("bản cài .deb", () => {
  it("được mời cập nhật, lấy dung lượng của gói .deb và báo trước là phải nhập mật khẩu", async () => {
    vi.spyOn(navigator, "platform", "get").mockReturnValue("Linux x86_64");
    const handle = fake([], { rawJson: { platforms: { "linux-x86_64-appimage": { size: 1 }, "linux-x86_64-deb": { size: 2 } } } });
    const { result } = setup(async () => handle, {}, { support: async () => "supportedDeb" });
    await act(() => result.current.check());
    expect(result.current.state).toMatchObject({ kind: "available", size: 2, needsPassword: true });
    await act(() => result.current.download());
    expect(result.current.state).toMatchObject({ kind: "ready", needsPassword: true });
    await act(() => result.current.restart());
    expect(handle.install).toHaveBeenCalled();
  });
});

describe("tải ở nền", () => {
  it("tải xong khi hộp thoại đã đóng: báo sẵn sàng, không tự cài", async () => {
    const handle = fake();
    const { result, onNews } = setup(async () => handle);
    await act(() => result.current.check());
    act(() => result.current.closeDialog());
    await act(() => result.current.download());
    expect(result.current.state).toMatchObject({ kind: "ready", version: "0.2.0" });
    expect(kinds(onNews)).toEqual(["ready"]);
    expect(handle.install).not.toHaveBeenCalled();
  });

  it("hộp thoại đang mở thì không hiện thêm toast", async () => {
    const { result, onNews } = setup(async () => fake());
    await act(() => result.current.check());
    await act(() => result.current.download());
    act(() => result.current.closeDialog());
    expect(onNews).not.toHaveBeenCalled();
  });

  it("đang dịch vẫn tải được; dịch xong mới báo sẵn sàng", async () => {
    const { result, onNews, setBusy } = setup(async () => fake(), { busy: true });
    await act(() => result.current.check());
    act(() => result.current.closeDialog());
    await act(() => result.current.download());
    expect(result.current.state.kind).toBe("ready");
    expect(onNews).not.toHaveBeenCalled();
    setBusy(false);
    expect(kinds(onNews)).toEqual(["ready"]);
  });

  it("hàng nghìn mẩu dữ liệu chỉ vẽ lại theo từng phần trăm", async () => {
    let renders = 0;
    const handle = fake([], {
      download: vi.fn(async (onEvent) => {
        onEvent?.({ event: "Started", data: { contentLength: 20_000 } });
        for (let i = 0; i < 20_000; i++) {
          onEvent?.({ event: "Progress", data: { chunkLength: 1 } });
          if (i % 50 === 0) await Promise.resolve();
        }
      }),
    });
    const { storage } = memory();
    const services: UpdateServices = {
      check: async () => handle,
      support: async () => "supported",
      relaunch: async () => undefined,
      clearDownloads: vi.fn(async () => undefined),
      focus: vi.fn(async () => undefined),
      currentVersion: async () => "0.1.0",
      storage,
    };
    const flush = async () => undefined;
    const { result } = renderHook(() => {
      renders++;
      return useAppUpdate({ busy: false, flush, services, startupDelayMs: null });
    });
    await act(() => result.current.check());
    renders = 0;
    await act(() => result.current.download());
    expect(renders).toBeLessThan(110);
  });

  it("lỗi khi tải: báo lỗi, Thử lại thì tải lại", async () => {
    const handle = fake();
    vi.mocked(handle.download).mockRejectedValueOnce(new Error("connection reset"));
    const { result, onNews } = setup(async () => handle);
    await act(() => result.current.check());
    act(() => result.current.closeDialog());
    await act(() => result.current.download());
    expect(result.current.state).toMatchObject({ kind: "error", step: "download", detail: "connection reset" });
    expect(kinds(onNews)).toEqual(["failed"]);
    await act(() => result.current.retry());
    expect(result.current.state.kind).toBe("ready");
  });

  it("kiểm tra lại sau khi tải xong không làm mất gói đã tải", async () => {
    const calls: string[] = [];
    const check = vi.fn(async () => fake(calls));
    const { result } = setup(check, {}, {}, calls);
    await act(() => result.current.check());
    await act(() => result.current.download());
    act(() => result.current.closeDialog());
    await act(() => result.current.check());
    expect(result.current.dialogOpen).toBe(true);
    await act(() => result.current.restart());
    expect(calls).toEqual(["download", "install", "relaunch"]);
    expect(check).toHaveBeenCalledTimes(1);
  });

  it("bấm tải khi một lượt kiểm ngầm chưa xong: kết quả kiểm không thay bản đang tải", async () => {
    let answer: (v: UpdateHandle) => void = () => undefined;
    const first = fake();
    const second = fake();
    const check = vi
      .fn<UpdateServices["check"]>()
      .mockResolvedValueOnce(first)
      .mockImplementationOnce(() => new Promise((r) => (answer = r)));
    const { result } = setup(check);
    await act(() => result.current.check({ silent: true }));
    let done: Promise<void> = Promise.resolve();
    await act(async () => void (done = result.current.check({ silent: true })));
    await act(() => result.current.download());
    await act(async () => {
      answer(second);
      await done;
    });
    expect(second.close).toHaveBeenCalled();
    await act(() => result.current.restart());
    expect(first.install).toHaveBeenCalledTimes(1);
  });
});

describe("khởi động lại để cập nhật", () => {
  async function ready(...args: Parameters<typeof setup>) {
    const t = setup(...args);
    await act(() => t.result.current.check());
    await act(() => t.result.current.download());
    return t;
  }

  it("ghi nốt dữ liệu, nhớ tài liệu đang mở, cài rồi mở lại theo đúng thứ tự", async () => {
    const calls: string[] = [];
    const flush = vi.fn(async () => void calls.push("flush"));
    const { result, data } = await ready(async () => fake(calls), { flush, currentDoc: () => "/s/a.pdf" }, {}, calls);
    await act(() => result.current.restart());
    expect(calls).toEqual(["download", "flush", "install", "relaunch"]);
    expect(data.pending).toEqual({ from: "0.1.0", version: "0.2.0", notes: "- Mới", doc: "/s/a.pdf" });
  });

  it("đang dịch thì không cài, gói đã tải được giữ", async () => {
    const handle = fake();
    const { result, setBusy } = await ready(async () => handle, { busy: true });
    await act(() => result.current.restart());
    expect(handle.install).not.toHaveBeenCalled();
    expect(result.current.state.kind).toBe("ready");
    setBusy(false);
    await act(() => result.current.restart());
    expect(handle.download).toHaveBeenCalledTimes(1);
    expect(handle.install).toHaveBeenCalledTimes(1);
  });

  it("lượt dịch bắt đầu trong lúc ghi dữ liệu: dừng trước khi cài", async () => {
    const handle = fake();
    let written: () => void = () => undefined;
    const t = await ready(async () => handle, { flush: () => new Promise<void>((r) => (written = r)) });
    let done: Promise<void> = Promise.resolve();
    await act(async () => void (done = t.result.current.restart()));
    expect(t.result.current.state.kind).toBe("installing");
    t.setBusy(true);
    await act(async () => {
      written();
      await done;
    });
    expect(handle.install).not.toHaveBeenCalled();
    expect(t.result.current.state.kind).toBe("ready");
  });

  it("cài lỗi: báo lỗi, xóa ghi nhớ; Thử lại không phải tải lại", async () => {
    const handle = fake();
    vi.mocked(handle.install).mockRejectedValueOnce(new Error("Permission denied (os error 13)"));
    const { result, data, services } = await ready(async () => handle);
    await act(() => result.current.restart());
    expect(result.current.state).toMatchObject({ kind: "error", step: "install", message: expect.stringContaining("quyền ghi") });
    expect(data.pending).toBeNull();
    await act(() => result.current.retry());
    expect(handle.download).toHaveBeenCalledTimes(1);
    expect(services.relaunch).toHaveBeenCalledTimes(1);
  });

  it("cài xong nhưng mở lại lỗi: Thử lại chỉ mở lại, không cài lần nữa", async () => {
    const handle = fake();
    const relaunch = vi.fn<() => Promise<void>>().mockRejectedValueOnce(new Error("spawn")).mockResolvedValue(undefined);
    const { result } = await ready(async () => handle, {}, { relaunch });
    await act(() => result.current.restart());
    await act(() => result.current.retry());
    expect(handle.install).toHaveBeenCalledTimes(1);
    expect(relaunch).toHaveBeenCalledTimes(2);
  });
});

describe("lần mở đầu sau cập nhật", () => {
  const pending = { from: "0.1.0", version: "0.2.0", notes: "- Mới", doc: "/s/a.pdf" };

  it("đã là bản mới: báo xong, có ghi chú và mở lại tài liệu", async () => {
    const onResume = vi.fn();
    const svc = { storage: memory(pending).storage, currentVersion: async () => "0.2.0" };
    const { result, onNews } = setup(async () => null, { onResume }, svc);
    await waitFor(() => expect(kinds(onNews)).toEqual(["updated"]));
    expect(onResume).toHaveBeenCalledWith("/s/a.pdf");
    act(() => result.current.openWhatsNew());
    expect(result.current.whatsNew).toEqual({ version: "0.2.0", notes: "- Mới", open: true });
  });

  it("vẫn là bản cũ: báo chưa cập nhật được", async () => {
    const { result, onNews } = setup(async () => null, {}, { storage: memory(pending).storage });
    await waitFor(() => expect(kinds(onNews)).toEqual(["incomplete"]));
    expect(result.current.whatsNew).toBeNull();
  });
});
