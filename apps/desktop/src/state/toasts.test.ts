import { describe, expect, it } from "vitest";
import { createToasts, type ToastApi, type ToastData, type ToastId, UNDO_LABEL } from "./toasts";

/** Fake Sonner: remembers the toasts shown; updating the same id replaces the content, like sonner. */
function fakeSonner() {
  const shown = new Map<ToastId, { message: string; kind: "show" | "error"; data: ToastData }>();
  const dismissed: ToastId[] = [];
  const api: ToastApi = {
    show: (message, data) => (shown.set(data.id, { message, kind: "show", data }), data.id),
    error: (message, data) => (shown.set(data.id, { message, kind: "error", data }), data.id),
    dismiss: (id) => {
      dismissed.push(id);
      shown.delete(id);
    },
  };
  const click = async (id: ToastId) => {
    const t = shown.get(id)!;
    shown.delete(id); // sonner closes the toast when its action button is pressed
    t.data.action!.onClick({} as never);
    t.data.onDismiss?.();
    for (let i = 0; i < 5; i++) await Promise.resolve();
  };
  return { api, shown, dismissed, click, list: () => [...shown.values()] };
}

describe("toasts", () => {
  it("đổi tài liệu thì đóng toast của tài liệu cũ, giữ toast không thuộc tài liệu nào", () => {
    const s = fakeSonner();
    const t = createToasts(s.api);
    t.setDocument("/a-vi");
    const a = t.show("Đã lưu ghi chú", { scope: "/a-vi", undo: () => true });
    const job = t.show("Đang dịch b.pdf", { scope: "job-1" });
    const free = t.show("Đã thêm 2 file vào Thư viện");
    t.setDocument("/a-vi"); // same document: nothing is closed
    expect(s.dismissed).toEqual([]);
    t.setDocument("/b-vi");
    expect(s.dismissed).toEqual([a]);
    expect([...s.shown.keys()]).toEqual([job, free]);
    t.closeScope("job-1");
    expect([...s.shown.keys()]).toEqual([free]);
  });

  it("Hoàn tác trả false hay ném lỗi thì hiện toast lỗi không tự tắt", async () => {
    const s = fakeSonner();
    const t = createToasts(s.api);
    const id = t.show("Đã bỏ a.pdf khỏi hàng đợi", { scope: "job-1", undo: () => false });
    expect(s.shown.get(id)!.data.action!.label).toBe(UNDO_LABEL);
    await s.click(id);
    const [err] = s.list();
    expect(err).toMatchObject({ kind: "error", message: "Không hoàn tác được: Đã bỏ a.pdf khỏi hàng đợi" });
    expect(err.data.duration).toBe(Number.POSITIVE_INFINITY);
    const thrown = t.show("Đã quên x.pdf", { undo: async () => Promise.reject(new Error("đĩa")) });
    await s.click(thrown);
    expect(s.list().filter((x) => x.kind === "error")).toHaveLength(2);
    const ok = t.show("Đã quên y.pdf", { undo: async () => true });
    await s.click(ok);
    expect(s.list().filter((x) => x.kind === "error")).toHaveLength(2);
  });

  it("nhiều lần xóa liên tiếp gộp thành một toast; Hoàn tác trả lại tất cả, mới nhất trước", async () => {
    const s = fakeSonner();
    const t = createToasts(s.api);
    const undone: string[] = [];
    const first = t.deleted("highlight", () => (undone.push("h1"), true), "/a-vi");
    const second = t.deleted("highlight", () => (undone.push("h2"), true), "/a-vi");
    const third = t.deleted("highlight", () => (undone.push("h3"), true), "/a-vi");
    expect(new Set([first, second, third]).size).toBe(1);
    expect(s.list().map((x) => x.message)).toEqual(["Đã xóa 3 highlight"]);
    await s.click(first);
    expect(undone).toEqual(["h3", "h2", "h1"]);
    expect(s.list()).toEqual([]);
    // the old toast is closed: the next delete opens a new toast, counting again from 1
    const next = t.deleted("highlight", () => true, "/a-vi");
    expect(next).not.toBe(first);
    expect(s.list().map((x) => x.message)).toEqual(["Đã xóa 1 highlight"]);
  });

  it("xóa khác loại, khác tài liệu, hay sau khi toast tự tắt thì không gộp; một lần hoàn tác hỏng là báo lỗi", async () => {
    const s = fakeSonner();
    const t = createToasts(s.api);
    const a = t.deleted("highlight", () => true, "/a-vi");
    const b = t.deleted("ghi chú", () => true, "/a-vi");
    const c = t.deleted("ghi chú", () => true, "/b-vi");
    expect(new Set([a, b, c]).size).toBe(3);
    s.shown.get(c)!.data.onAutoClose!();
    const d = t.deleted("ghi chú", () => false, "/b-vi");
    expect(d).not.toBe(c);
    const e = t.deleted("ghi chú", () => true, "/b-vi");
    expect(e).toBe(d);
    await s.click(d);
    expect(s.list().find((x) => x.kind === "error")?.message).toBe("Không hoàn tác được: Đã xóa 2 ghi chú");
  });
});
