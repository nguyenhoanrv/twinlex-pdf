// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UpdateDialog, WhatsNewDialog } from "./update-dialog";
import type { AppUpdate, UpdateState } from "./use-app-update";

afterEach(cleanup);

const make = (state: UpdateState, extra: Partial<AppUpdate> = {}): AppUpdate => ({
  state,
  currentVersion: "0.1.0",
  dialogOpen: true,
  busy: false,
  whatsNew: null,
  check: vi.fn(async () => undefined),
  download: vi.fn(async () => undefined),
  restart: vi.fn(async () => undefined),
  retry: vi.fn(async () => undefined),
  closeDialog: vi.fn(),
  openDialog: vi.fn(),
  openWhatsNew: vi.fn(),
  closeWhatsNew: vi.fn(),
  ...extra,
});
const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;
const MB = 1024 * 1024;

describe("UpdateDialog", () => {
  it("bản mới: phần nổi bật, dung lượng, và phần đầy đủ khi bấm", () => {
    const update = make({
      kind: "available",
      version: "0.2.0",
      size: 340 * MB,
      notes: "Sửa lỗi **quan trọng**\n\n### Chi tiết\n\n- việc nhỏ",
    });
    render(<UpdateDialog update={update} />);
    expect(screen.getByText("Có bản mới 0.2.0")).toBeTruthy();
    expect(screen.getByText(/Cần tải 340 MB/)).toBeTruthy();
    expect(screen.getByText("quan trọng")).toBeTruthy();
    expect(screen.queryByText("việc nhỏ")).toBeNull();
    fireEvent.click(button("Xem đầy đủ"));
    expect(screen.getByText("việc nhỏ")).toBeTruthy();
    fireEvent.click(button("Tải bản mới"));
    expect(update.download).toHaveBeenCalled();
  });

  it("đang tải: có tiến độ và đóng được", () => {
    const update = make({ kind: "downloading", version: "0.2.0", downloaded: 50 * MB, total: 100 * MB });
    render(<UpdateDialog update={update} />);
    expect(screen.getByText("50 MB / 100 MB · 50%")).toBeTruthy();
    fireEvent.click(button("Đóng, tải tiếp ở nền"));
    expect(update.closeDialog).toHaveBeenCalled();
  });

  it("đã tải: bấm khởi động lại; đang dịch thì khóa nút và nói lý do", () => {
    const state: UpdateState = { kind: "ready", version: "0.2.0", size: null };
    const update = make(state);
    const { rerender } = render(<UpdateDialog update={update} />);
    fireEvent.click(button("Khởi động lại để cập nhật"));
    expect(update.restart).toHaveBeenCalled();
    rerender(<UpdateDialog update={make(state, { busy: true })} />);
    expect(button("Khởi động lại để cập nhật").disabled).toBe(true);
    expect(screen.getByText(/App đang dịch/)).toBeTruthy();
  });

  it("đang cài: không có nút nào để đóng", () => {
    render(<UpdateDialog update={make({ kind: "installing", version: "0.2.0" })} />);
    expect(screen.queryAllByRole("button")).toHaveLength(0);
  });

  it("lỗi: có Thử lại, tải thủ công và lỗi gốc", () => {
    const update = make({ kind: "error", step: "download", message: "Mất kết nối", detail: "reset" });
    render(<UpdateDialog update={update} />);
    expect(screen.getByText("Không cập nhật được")).toBeTruthy();
    expect(button("Tải thủ công ở trang Releases")).toBeTruthy();
    expect(screen.getByText("reset")).toBeTruthy();
    fireEvent.click(button("Thử lại"));
    expect(update.retry).toHaveBeenCalled();
  });

  it("Có gì mới: ghi chú của bản vừa cài", () => {
    render(<WhatsNewDialog update={make({ kind: "idle" }, { whatsNew: { version: "0.2.0", notes: "- Mới", open: true } })} />);
    expect(screen.getByText("Có gì mới trong bản 0.2.0")).toBeTruthy();
    expect(screen.getByText("Mới")).toBeTruthy();
  });
});
