// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../../state/toasts", () => ({ toasts: { deleted: vi.fn(), show: vi.fn(), error: vi.fn() } }));

import { NotesStore } from "../../state/notes";
import { toasts } from "../../state/toasts";
import type { Highlight, NotesFile } from "../../translate/sidecar";
import { ExportNotes, filterNotes, NotesTab } from "./notes-tab";
import { fakeReader, giveTabsHeight, translationOf, withState } from "./test-utils";

giveTabsHeight();

afterEach(() => {
  cleanup();
  vi.mocked(toasts.deleted).mockClear();
});

const hl = (id: string, page: number, over: Partial<Highlight> = {}): Highlight => ({
  id,
  paragraph_id: "p",
  side: "dst",
  page,
  color: "yellow",
  rects: [[0.1, 0.1, 0.2, 0.2]],
  text: `chữ ${id}`,
  offset: 0,
  created_at: "2026-11-21",
  ...over,
});

async function notesStore(highlights: Highlight[]) {
  const files: Record<string, NotesFile> = { "/a/b-vi": { version: 2, highlights } };
  const store = new NotesStore("/a/b-vi", () => undefined, { load: async (d) => files[d], save: async (d, n) => void (files[d] = n) });
  await store.load();
  return { store, files };
}

describe("tab Ghi chú", () => {
  it("liệt kê theo trang, có màu, trang và nhãn mở rộng; bấm để tới; sửa mở thẻ ghi chú; xóa có Hoàn tác", async () => {
    const { store, files } = await notesStore([hl("b", 3, { color: "red" }), hl("a", 1, { note: "ghi chú **cũ**", needs_review: true })]);
    const reader = fakeReader();
    const onEditNote = vi.fn();
    render(withState(<NotesTab store={store} reader={reader} onEditNote={onEditNote} />, { translation: translationOf() }));
    const list = screen.getByRole("list", { name: "Highlight và ghi chú" });
    const items = within(list).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(items[0].textContent).toContain("chữ a");
    expect(items[0].textContent).toContain("Ý chính");
    expect(items[0].textContent).toContain("Trang 1 · bản dịch");
    expect(within(items[0]).getByText("cũ").tagName).toBe("STRONG");
    expect(items[1].textContent).toContain("Dịch sai");
    expect(screen.getByText("Đã mở rộng thành cả đoạn")).toBeTruthy();
    expect(screen.queryByText("Cần xem lại")).toBeNull();
    fireEvent.click(screen.getByText("chữ b"));
    expect(reader.overlay.revealHighlight).toHaveBeenCalledWith(expect.objectContaining({ id: "b" }));
    fireEvent.click(screen.getByRole("button", { name: "Sửa ghi chú trang 1" }));
    expect(onEditNote).toHaveBeenCalledWith("a");

    fireEvent.click(screen.getByRole("button", { name: "Xóa highlight trang 3" }));
    await act(() => store.flush());
    expect(files["/a/b-vi"].highlights.map((h) => h.id)).toEqual(["a"]);
    const [noun, undo, scope] = vi.mocked(toasts.deleted).mock.calls[0];
    expect(noun).toBe("highlight");
    expect(scope).toBe("/a/b-vi");
    await act(async () => {
      expect(await undo()).toBe(true);
      await store.flush();
    });
    expect(files["/a/b-vi"].highlights.map((h) => h.id).sort()).toEqual(["a", "b"]);
  });

  it("sách có hàng trăm highlight: chỉ dựng các mục gần phần đang xem, vẫn cho biết tổng số", async () => {
    const { store } = await notesStore(Array.from({ length: 900 }, (_, i) => hl(`n${i}`, i + 1)));
    render(withState(<NotesTab store={store} reader={null} onEditNote={vi.fn()} />, { translation: translationOf() }));
    const items = within(screen.getByRole("list", { name: "Highlight và ghi chú" })).getAllByRole("listitem");
    expect(items.length).toBeGreaterThan(3);
    expect(items.length).toBeLessThan(60);
    expect(items[0].getAttribute("aria-setsize")).toBe("900");
  });

  it("lọc theo 4 màu và chỉ mục có ghi chú", async () => {
    const { store } = await notesStore([
      hl("y", 1),
      hl("b", 2, { color: "blue", note: "xem" }),
      hl("g", 3, { color: "green", note: "  " }),
    ]);
    render(withState(<NotesTab store={store} reader={null} onEditNote={vi.fn()} />, { translation: translationOf() }));
    const shown = () => within(screen.getByRole("list", { name: "Highlight và ghi chú" })).getAllByRole("listitem").length;
    expect(shown()).toBe(3);
    fireEvent.click(screen.getByRole("button", { name: "Cần xem lại · 1" }));
    expect(shown()).toBe(1);
    fireEvent.click(screen.getByRole("button", { name: /Ghi nhớ · 1/ }));
    expect(screen.getByText("chữ g")).toBeTruthy();
    fireEvent.click(screen.getByRole("switch"));
    expect(screen.getByText("Không có mục nào khớp bộ lọc.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Tất cả · 3/ }));
    expect(shown()).toBe(1);
    expect(filterNotes([hl("y", 1), hl("b", 2, { color: "blue", note: "x" })], "all", true).map((h) => h.id)).toEqual(["b"]);
  });

  it("chưa có highlight hay chưa có bản dịch: giải thích", async () => {
    const { store } = await notesStore([]);
    const { unmount } = render(withState(<NotesTab store={store} reader={null} onEditNote={vi.fn()} />));
    expect(screen.getByText(/Chưa có highlight/)).toBeTruthy();
    unmount();
    render(withState(<NotesTab store={null} reader={null} onEditNote={vi.fn()} />));
    expect(screen.getByText(/Dịch tài liệu/)).toBeTruthy();
  });

  it("Xuất PDF nằm ở đầu tab và mở khung chọn bên", async () => {
    const { store } = await notesStore([hl("a", 1)]);
    const onExport = vi.fn(async () => null);
    render(withState(<NotesTab store={store} reader={null} onEditNote={vi.fn()} onExport={onExport} />, { translation: translationOf() }));
    fireEvent.click(screen.getByRole("button", { name: "Xuất PDF" }));
    expect(screen.getByRole("group", { name: "Xuất ghi chú" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Đóng" }));
    expect(screen.queryByRole("group", { name: "Xuất ghi chú" })).toBeNull();
  });
});

describe("Xuất ghi chú", () => {
  it("chọn bên, xuất, hiện số chú thích và lý do bỏ qua, mở trong Preview", async () => {
    const onExport = vi.fn(async () => ({
      annotations: 3,
      skipped: [{ id: "h9", reason: "trang 99 ngoài tài liệu" }],
      out_path: "/x/ra.pdf",
    }));
    const onOpen = vi.fn(async () => undefined);
    render(withState(<ExportNotes onExport={onExport} onOpenExported={onOpen} onClose={vi.fn()} />, { translation: translationOf() }));
    fireEvent.click(screen.getByRole("radio", { name: "Bản dịch" }));
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Chọn nơi lưu…" })));
    expect(onExport).toHaveBeenCalledWith("dst");
    expect(screen.getByRole("status").textContent).toContain("Đã xuất 3 chú thích, bỏ qua 1");
    expect(screen.getByRole("status").textContent).toContain("trang 99 ngoài tài liệu");
    fireEvent.click(screen.getByRole("button", { name: "Mở trong Preview" }));
    expect(onOpen).toHaveBeenCalledWith("/x/ra.pdf");
  });

  it("lỗi hiện rõ; đóng hộp thoại lưu thì không báo gì; chưa có bản dịch thì không chọn được bản dịch", async () => {
    const onExport = vi.fn().mockRejectedValueOnce("Không xuất được ghi chú: lỗi lõi").mockResolvedValueOnce(null);
    render(withState(<ExportNotes onExport={onExport} onClose={vi.fn()} />, { translation: null }));
    expect(screen.getByRole("radio", { name: "Bản dịch" }).getAttribute("aria-disabled")).toBe("true");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Chọn nơi lưu…" })));
    expect(onExport).toHaveBeenCalledWith("src");
    expect(screen.getByRole("alert").textContent).toContain("lỗi lõi");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Chọn nơi lưu…" })));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("status")).toBeNull();
  });
});
