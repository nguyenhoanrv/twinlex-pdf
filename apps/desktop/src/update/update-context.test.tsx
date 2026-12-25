// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { UpdateButton } from "./update-button";
import { UpdateProvider, useUpdateCheck } from "./update-context";
import type { UpdateHandle, UpdateServices } from "./use-app-update";

afterEach(cleanup);

it("nút trên thanh tiêu đề theo tiến độ tải, còn khung app không vẽ lại", async () => {
  let progress: (bytes: number) => void = () => undefined;
  let finish: () => void = () => undefined;
  const handle: UpdateHandle = {
    version: "0.2.0",
    cached: async () => false,
    download: (onEvent) => {
      onEvent?.({ event: "Started", data: { contentLength: 100 } });
      progress = (chunkLength) => onEvent?.({ event: "Progress", data: { chunkLength } });
      return new Promise<void>((r) => (finish = r));
    },
    install: async () => undefined,
    close: async () => undefined,
  };
  const services: UpdateServices = {
    check: async () => handle,
    support: async () => "supported",
    relaunch: async () => undefined,
    clearDownloads: vi.fn(async () => undefined),
    focus: vi.fn(async () => undefined),
    currentVersion: async () => "0.1.0",
    storage: {
      announced: async () => null,
      setAnnounced: async () => undefined,
      setPending: async () => undefined,
      clearPending: async () => undefined,
      takePending: async () => null,
    },
  };
  let check: ReturnType<typeof useUpdateCheck> = null;
  const shellRenders = vi.fn();
  function Shell() {
    check = useUpdateCheck();
    shellRenders();
    return <UpdateButton />;
  }
  render(
    <UpdateProvider busy={false} flush={async () => undefined} services={services} startupDelayMs={null}>
      <Shell />
    </UpdateProvider>,
  );
  expect(screen.queryByRole("button")).toBeNull();
  await act(async () => check?.({ dialog: true }));
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "Tải bản mới" })));
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "Đóng, tải tiếp ở nền" })));
  await act(async () => progress(42));
  expect(screen.getByText("Đang tải 42%")).toBeTruthy();
  await act(async () => finish());
  expect(screen.getByText("Khởi động lại để cập nhật")).toBeTruthy();
  expect(shellRenders).toHaveBeenCalledTimes(1);
});
