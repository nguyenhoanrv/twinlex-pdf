// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type OverrideEntry, type OverridesIO, OverridesStore, overridesFile } from "../state/edits";
import { createToasts, type ToastApi, type ToastData } from "../state/toasts";
import { discardOverride, RejectedCard } from "./rejected-card";

afterEach(cleanup);

/** An edit rejected by the guard (missing the number 3,5 from the source text): Undo must still be able to restore it. */
const rejected: OverrideEntry = { id: "p1-03", source_key: "k3", src_text: "Value 3.5 here", translation: "Giá trị ở đây" };
const other: OverrideEntry = { id: "p2-01", source_key: "k4", src_text: "Other", translation: "Khác" };

async function store() {
  const io: OverridesIO = { load: async () => overridesFile([rejected, other]), save: vi.fn(async () => undefined) };
  const s = new OverridesStore("/d/a-vi", () => undefined, io);
  await s.load();
  return s;
}

function fakeToasts() {
  const shown: { message: string; data: ToastData }[] = [];
  const errors: string[] = [];
  const api: ToastApi = {
    show: (message, data) => (shown.push({ message, data }), data.id),
    error: (message, data) => (errors.push(message), data.id),
    dismiss: vi.fn(),
  };
  return { toasts: createToasts(api), shown, errors };
}

const click = (data: ToastData) => data.action!.onClick({} as React.MouseEvent<HTMLButtonElement, MouseEvent>);
const settle = () => new Promise((r) => setTimeout(r, 0));

describe("Bỏ chỗ sửa", () => {
  it("gọi overrides.restore, hiện toast Hoàn tác; Hoàn tác đặt lại đúng mục cũ", async () => {
    const s = await store();
    const restore = vi.spyOn(s, "restore");
    const t = fakeToasts();
    discardOverride(s, "p1-03", () => false, "/d/a-vi", t.toasts);
    expect(restore).toHaveBeenCalledWith("p1-03");
    expect(s.get("p1-03")).toBeNull();
    expect(t.shown[0].message).toBe("Đã bỏ chỗ sửa");
    expect(t.shown[0].data.action?.label).toBe("Hoàn tác");
    click(t.shown[0].data);
    await settle();
    expect(s.get("p1-03")).toEqual(rejected);
    expect(t.errors).toEqual([]);
  });

  it("Hoàn tác bị khóa khi job dựng lại đã bắt đầu: không đặt lại, báo không hoàn tác được", async () => {
    const s = await store();
    const t = fakeToasts();
    let rebuilding = false;
    discardOverride(s, "p1-03", () => rebuilding, "/d/a-vi", t.toasts);
    rebuilding = true;
    click(t.shown[0].data);
    await settle();
    expect(s.get("p1-03")).toBeNull();
    expect(t.errors).toEqual(["Không hoàn tác được: Đã bỏ chỗ sửa"]);
  });

  it("đã sửa lại đoạn đó trước khi Hoàn tác thì không đè bản mới; đoạn không có bản sửa thì không làm gì", async () => {
    const s = await store();
    const t = fakeToasts();
    discardOverride(s, "p1-03", () => false, "/d/a-vi", t.toasts);
    expect(s.reinstate({ ...rejected, translation: "bản mới" })).toBe(true);
    click(t.shown[0].data);
    await settle();
    expect(s.get("p1-03")?.translation).toBe("bản mới");
    expect(discardOverride(s, "khong-co", () => false, null, t.toasts)).toBeNull();
    expect(t.shown).toHaveLength(1);
  });
});

describe("RejectedCard", () => {
  const props = () => ({
    target: { id: "p1-03", anchor: { top: 100, bottom: 118, left: 40, right: 110 } },
    reason: "Bản sửa thiếu số 3,5 của chữ gốc.",
    attempt: "Giá trị ở đây",
    locked: null as string | null,
    compact: false,
    onFix: vi.fn(),
    onDiscard: vi.fn(),
    onClose: vi.fn(),
  });

  it("hiện lý do và bản đã sửa; Sửa lại và Bỏ chỗ sửa gọi đúng; thẻ mang pt-ui", async () => {
    const p = props();
    render(<RejectedCard {...p} />);
    expect(await screen.findByText("Bản sửa thiếu số 3,5 của chữ gốc.")).toBeTruthy();
    expect(screen.getByText("Giá trị ở đây")).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "Chỗ sửa bị từ chối" }).closest(".pt-ui")).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Sửa lại" }));
    expect(p.onFix).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Bỏ chỗ sửa" }));
    expect(p.onDiscard).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Đóng" }));
    expect(p.onClose).toHaveBeenCalled();
  });

  it("lõi đang chạy trên tài liệu này: khóa cả hai nút và nêu lý do", async () => {
    render(<RejectedCard {...props()} locked="Lõi đang dịch hoặc dựng lại tài liệu này; chờ xong rồi sửa." />);
    const discard = (await screen.findByRole("button", { name: "Bỏ chỗ sửa" })) as HTMLButtonElement;
    expect(discard.disabled).toBe(true);
    expect(discard.title).toContain("Lõi đang dịch");
    expect((screen.getByRole("button", { name: "Sửa lại" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("cửa sổ hẹp: thành ngăn kéo có cùng nội dung", async () => {
    render(<RejectedCard {...props()} compact />);
    expect(await screen.findByText("Bản sửa thiếu số 3,5 của chữ gốc.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Bỏ chỗ sửa" }).closest(".pt-ui")).not.toBeNull();
  });
});
