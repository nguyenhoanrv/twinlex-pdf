// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ParagraphCard, type ParagraphCardProps } from "./paragraph-card";

afterEach(cleanup);

function props(more: Partial<ParagraphCardProps> = {}): ParagraphCardProps {
  return {
    anchor: { top: 100, bottom: 160, left: 100, right: 500 },
    page: 3,
    mode: "view",
    translation: "Bộ mã hóa đọc cả câu.",
    original: "The encoder reads the whole sentence.",
    terms: [{ source: "encoder", target: "bộ mã hóa" }],
    highlight: null,
    highlightBlocked: null,
    edited: null,
    rejected: null,
    edit: { blocked: null, onEdit: vi.fn() },
    actions: {
      color: vi.fn(),
      unmark: vi.fn(),
      note: vi.fn(),
      saveNote: vi.fn(async () => null),
      back: vi.fn(),
      explain: vi.fn(),
      ask: vi.fn(),
    },
    onKey: vi.fn(() => true),
    onClose: vi.fn(),
    ...more,
  };
}

const card = () => screen.getByRole("dialog", { name: "Đoạn văn trang 3" });

describe("thẻ đoạn", () => {
  it("hiện bản dịch, thuật ngữ, bản gốc; đoạn chưa đánh dấu thì không có nút bỏ đánh dấu", () => {
    const p = props();
    render(<ParagraphCard {...p} />);
    expect(card().textContent).toContain("Bộ mã hóa đọc cả câu.");
    expect(card().textContent).toContain("The encoder reads the whole sentence.");
    expect(within(card()).getByRole("list", { name: "Thuật ngữ trong đoạn" }).textContent).toContain("encoder");
    expect(within(card()).queryByRole("button", { name: "Bỏ đánh dấu" })).toBeNull();
    fireEvent.click(within(card()).getByRole("button", { name: /^Highlight xanh dương/i }));
    expect(p.actions.color).toHaveBeenCalledWith("blue");
    fireEvent.click(within(card()).getByRole("button", { name: "Sửa bản dịch" }));
    expect(p.edit!.onEdit).toHaveBeenCalled();
  });

  it("Giải thích và Hỏi AI dùng phần chữ đang bôi trong thẻ, không bôi thì cả đoạn", () => {
    const p = props();
    render(<ParagraphCard {...p} />);
    fireEvent.click(within(card()).getByRole("button", { name: "Giải thích" }));
    expect(p.actions.explain).toHaveBeenLastCalledWith(null);
    const original = card().querySelector('[data-quote="src"]')!;
    const range = document.createRange();
    range.setStart(original.firstChild!, 4);
    range.setEnd(original.firstChild!, 11);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.click(within(card()).getByRole("button", { name: "Hỏi AI" }));
    expect(p.actions.ask).toHaveBeenLastCalledWith({ text: "encoder", side: "src" });
    window.getSelection()!.removeAllRanges();
  });

  it("chỗ sửa bị từ chối: lý do, bản đã sửa, sửa lại và bỏ; đang chạy lõi thì khóa hai nút", () => {
    const rejected = { reason: "Thiếu con số 3,5.", attempt: "Giá trị ở đây", blocked: null, onFix: vi.fn(), onDiscard: vi.fn() };
    render(<ParagraphCard {...props({ rejected })} />);
    expect(screen.getByRole("alert").textContent).toContain("Thiếu con số 3,5.");
    expect(screen.getByRole("alert").textContent).toContain("Giá trị ở đây");
    fireEvent.click(screen.getByRole("button", { name: "Sửa lại" }));
    fireEvent.click(screen.getByRole("button", { name: "Bỏ chỗ sửa" }));
    expect(rejected.onFix).toHaveBeenCalled();
    expect(rejected.onDiscard).toHaveBeenCalled();
    cleanup();
    render(<ParagraphCard {...props({ rejected: { ...rejected, blocked: "Đang dịch" } })} />);
    expect((screen.getByRole("button", { name: "Sửa lại" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("phím một chữ trong thẻ được chuyển ra ngoài; đang gõ ghi chú thì không, ⌘Enter lưu", async () => {
    const p = props();
    const view = render(<ParagraphCard {...p} />);
    fireEvent.keyDown(card(), { key: "h" });
    expect(p.onKey).toHaveBeenCalledTimes(1);
    view.rerender(<ParagraphCard {...p} mode="note" />);
    const input = screen.getByRole("textbox", { name: "Ghi chú của bạn" });
    fireEvent.change(input, { target: { value: "ý chính" } });
    fireEvent.keyDown(input, { key: "h" });
    expect(p.onKey).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(input, { key: "Enter", metaKey: true });
    await vi.waitFor(() => expect(p.actions.saveNote).toHaveBeenCalledWith("ý chính"));
  });
});
