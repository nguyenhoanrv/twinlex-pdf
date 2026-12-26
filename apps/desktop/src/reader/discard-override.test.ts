// @vitest-environment happy-dom
import { cleanup } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type OverrideEntry, type OverridesIO, OverridesStore, overridesFile } from "../state/edits";
import { createToasts, type ToastApi, type ToastData } from "../state/toasts";
import { discardOverride } from "./discard-override";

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
