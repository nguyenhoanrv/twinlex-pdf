// @vitest-environment happy-dom
import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { type UpdateHandle, type UpdateServices, useAppUpdate } from "./use-app-update";

function fake(overrides: Partial<UpdateHandle> = {}) {
  const calls: string[] = [];
  const handle: UpdateHandle = {
    version: "0.2.0",
    date: "2026-12-01T00:00:00Z",
    body: "- Mới",
    download: vi.fn(async (onEvent) => {
      calls.push("download");
      onEvent?.({ event: "Started", data: { contentLength: 100 } });
      onEvent?.({ event: "Progress", data: { chunkLength: 40 } });
      onEvent?.({ event: "Finished" });
    }),
    install: vi.fn(async () => void calls.push("install")),
    ...overrides,
  };
  return { handle, calls };
}

const services = (check: UpdateServices["check"], calls: string[] = []): UpdateServices => ({
  check,
  relaunch: vi.fn(async () => void calls.push("relaunch")),
  currentVersion: async () => "0.1.0",
});

const setup = (svc: UpdateServices, extra: Partial<Parameters<typeof useAppUpdate>[0]> = {}) =>
  renderHook(() => useAppUpdate({ isBusy: () => false, flush: async () => undefined, services: svc, startupDelayMs: null, ...extra }));

describe("useAppUpdate", () => {
  it("báo có bản mới, kèm phiên bản hiện tại và ghi chú, rồi mở hộp thoại khi bấm tay", async () => {
    const { handle } = fake();
    const { result } = setup(services(async () => handle));
    await waitFor(() => expect(result.current.currentVersion).toBe("0.1.0"));
    await act(() => result.current.check());
    expect(result.current.state).toMatchObject({ kind: "available", version: "0.2.0", notes: "- Mới" });
    expect(result.current.dialogOpen).toBe(true);
  });

  it("bản cài không tự cập nhật (.deb, thư mục giải nén): không gọi check, tay thì báo, ngầm thì im", async () => {
    const check = vi.fn(async () => null);
    const { result } = setup({ ...services(check), supported: async () => false });
    await act(() => result.current.check({ silent: true }));
    expect(result.current.state).toEqual({ kind: "idle" });
    await act(() => result.current.check());
    expect(result.current.state).toEqual({ kind: "unsupported" });
    expect(check).not.toHaveBeenCalled();
  });

  it("thiếu khóa manifest cho loại gói: thông báo thân thiện, không lỗi thô", async () => {
    const { result } = setup(
      services(async () =>
        Promise.reject(new Error('None of the fallback platforms `["linux-x86_64-deb"]` were found in the response `platforms` object')),
      ),
    );
    await act(() => result.current.check());
    expect(result.current.state).toMatchObject({ kind: "error", message: expect.stringContaining("trang Releases") });
  });

  it("không có bản mới: upToDate", async () => {
    const { result } = setup(services(async () => null));
    await act(() => result.current.check());
    expect(result.current.state).toEqual({ kind: "upToDate" });
  });

  it("lỗi mạng: tay thì báo lỗi, ngầm thì chỉ ghi log", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const { result } = setup(services(async () => Promise.reject(new Error("offline"))));
    await act(() => result.current.check());
    expect(result.current.state).toMatchObject({ kind: "error" });
    await act(() => result.current.check({ silent: true }));
    expect(result.current.state).toEqual({ kind: "idle" });
    expect(warn).toHaveBeenCalled();
    warn.mockRestore();
  });

  it("kiểm ngầm thấy bản mới: gọi onAvailable, không mở hộp thoại", async () => {
    const { handle } = fake();
    const onAvailable = vi.fn();
    const { result } = setup(
      services(async () => handle),
      { onAvailable },
    );
    await act(() => result.current.check({ silent: true }));
    expect(onAvailable).toHaveBeenCalledWith("0.2.0", expect.any(Function));
    expect(result.current.dialogOpen).toBe(false);
  });

  it("kiểm tự động sau độ trễ khởi động", async () => {
    const check = vi.fn(async () => null);
    setup(services(check), { startupDelayMs: 10 });
    await waitFor(() => expect(check).toHaveBeenCalledTimes(1));
  });

  it("cài: tải, ghi nốt dữ liệu, cài rồi mở lại theo đúng thứ tự", async () => {
    const { handle, calls } = fake();
    const flush = vi.fn(async () => void calls.push("flush"));
    const { result } = setup(
      services(async () => handle, calls),
      { flush },
    );
    await act(() => result.current.check());
    await act(() => result.current.install());
    expect(calls).toEqual(["download", "flush", "install", "relaunch"]);
  });

  it("đang dịch thì không tải", async () => {
    const { handle } = fake();
    const { result } = setup(
      services(async () => handle),
      { isBusy: () => true },
    );
    await act(() => result.current.check());
    await act(() => result.current.install());
    expect(handle.download).not.toHaveBeenCalled();
    expect(result.current.state).toMatchObject({ kind: "available", warning: expect.stringContaining("Đang dịch") });
  });

  it("bắt đầu dịch trong lúc tải: dừng trước khi cài, lần sau không tải lại", async () => {
    const { handle } = fake();
    let busy = false;
    (handle.download as ReturnType<typeof vi.fn>).mockImplementation(async () => void (busy = true));
    const { result } = setup(
      services(async () => handle),
      { isBusy: () => busy },
    );
    await act(() => result.current.check());
    await act(() => result.current.install());
    expect(handle.install).not.toHaveBeenCalled();
    busy = false;
    await act(() => result.current.install());
    expect(handle.download).toHaveBeenCalledTimes(1);
    expect(handle.install).toHaveBeenCalledTimes(1);
  });

  it("lỗi khi tải: báo lỗi, không cài", async () => {
    const { handle } = fake({ download: vi.fn(async () => Promise.reject(new Error("mất mạng"))) });
    const { result } = setup(services(async () => handle));
    await act(() => result.current.check());
    await act(() => result.current.install());
    expect(result.current.state).toMatchObject({ kind: "error", message: expect.stringContaining("mất mạng") });
    expect(handle.install).not.toHaveBeenCalled();
  });
});
