// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

afterEach(cleanup);

import { UpdateDialog } from "./update-dialog";
import type { AppUpdate, UpdateState } from "./use-app-update";

const make = (state: UpdateState): AppUpdate => ({
  state,
  currentVersion: "0.1.0",
  dialogOpen: true,
  check: vi.fn(async () => undefined),
  install: vi.fn(async () => undefined),
  closeDialog: vi.fn(),
  openDialog: vi.fn(),
});

describe("UpdateDialog", () => {
  it("hiện phiên bản và ghi chú, nút Cập nhật bấm được", () => {
    const update = make({ kind: "available", version: "0.2.0", notes: "Sửa lỗi **quan trọng**" });
    render(<UpdateDialog update={update} />);
    expect(screen.getByText("Có bản mới 0.2.0")).toBeTruthy();
    expect(screen.getByText("quan trọng")).toBeTruthy();
    screen.getByRole("button", { name: "Cập nhật" }).click();
    expect(update.install).toHaveBeenCalled();
  });

  it("đang tải: có tiến độ, hai nút bị khóa", () => {
    render(<UpdateDialog update={make({ kind: "downloading", version: "0.2.0", downloaded: 50 * 1048576, total: 100 * 1048576 })} />);
    expect(screen.getByRole("progressbar")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Cập nhật" }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Để sau" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("đang cài: khóa nút", () => {
    render(<UpdateDialog update={make({ kind: "installing", version: "0.2.0" })} />);
    expect((screen.getByRole("button", { name: "Cập nhật" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("cảnh báo đang dịch hiện cho người dùng", () => {
    render(<UpdateDialog update={make({ kind: "available", version: "0.2.0", warning: "Đang dịch: hãy đợi" })} />);
    expect(screen.getByRole("alert").textContent).toContain("Đang dịch");
  });
});
