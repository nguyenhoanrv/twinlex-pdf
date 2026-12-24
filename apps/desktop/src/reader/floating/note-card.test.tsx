// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type HighlightTools, NoteCard } from "./note-card";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const anchor = { top: 300, bottom: 320, left: 100, right: 300 };
const tools = (over: Partial<HighlightTools> = {}): HighlightTools => ({
  onCopy: vi.fn(),
  onExplain: vi.fn(),
  onAsk: vi.fn(),
  onOpenNotes: vi.fn(),
  onRemove: vi.fn(),
  ...over,
});
const esc = () => fireEvent.keyDown(document.body, { key: "Escape" });

describe("NoteCard cho vùng chọn", () => {
  it("lưu được cả khi để trống (chỉ highlight) với màu đã chọn, lưu xong thì đóng", async () => {
    const onSave = vi.fn(() => null);
    const onClose = vi.fn();
    render(<NoteCard anchor={anchor} quote="BERT" color="yellow" onSave={onSave} onClose={onClose} />);
    const card = await screen.findByRole("dialog", { name: "Thêm ghi chú" });
    expect(card.closest(".pt-ui")).not.toBeNull();
    expect(screen.getByText("“BERT”")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Dịch sai (đỏ)" }));
    expect(screen.getByText("Dịch sai")).toBeTruthy();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Lưu ghi chú" })));
    expect(onSave).toHaveBeenCalledWith("", "red");
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("button", { name: "Bỏ highlight" })).toBeNull();
  });

  it("lưu hỏng thì giữ thẻ và chữ, báo lý do; Esc và Hủy đóng không lưu", async () => {
    const onSave = vi.fn(() => "Không lưu được highlight cho phần đã chọn.");
    const onClose = vi.fn();
    render(<NoteCard anchor={anchor} quote="BERT" color="yellow" onSave={onSave} onClose={onClose} />);
    const box = (await screen.findByLabelText("Nội dung ghi chú")) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "giữ lại" } });
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Lưu ghi chú" })));
    expect(screen.getByRole("alert").textContent).toContain("Không lưu được");
    expect(box.value).toBe("giữ lại");
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.keyDown(box, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Hủy" }));
    expect(onClose).toHaveBeenCalledTimes(2);
    expect(onSave).toHaveBeenCalledTimes(1);
  });

  it("bấm ra ngoài không đóng thẻ (không mất chữ đang gõ)", async () => {
    const onClose = vi.fn();
    render(<NoteCard anchor={anchor} quote="BERT" color="yellow" onSave={() => null} onClose={onClose} />);
    await screen.findByRole("dialog");
    fireEvent.pointerDown(document.body);
    fireEvent.mouseDown(document.body);
    fireEvent.click(document.body);
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "Thêm ghi chú" })).toBeTruthy();
  });
});

describe("NoteCard cho highlight đã có", () => {
  it("ghi chú markdown mở ra dạng đã render, không lộ dấu **; bấm Sửa ghi chú mới hiện ô nhập với nguyên văn", async () => {
    render(
      <NoteCard
        anchor={anchor}
        quote="BERT"
        color="yellow"
        initial={"**Hiểu nhanh:** *Knowledge area* là nhóm tác vụ"}
        tools={tools()}
        onSave={() => null}
        onClose={vi.fn()}
      />,
    );
    const view = await screen.findByTestId("note-view");
    expect(view.querySelector("strong")?.textContent).toBe("Hiểu nhanh:");
    expect(view.textContent).not.toContain("**");
    expect(screen.queryByLabelText("Nội dung ghi chú")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Sửa ghi chú" }));
    expect((screen.getByLabelText("Nội dung ghi chú") as HTMLTextAreaElement).value).toBe(
      "**Hiểu nhanh:** *Knowledge area* là nhóm tác vụ",
    );
    expect(screen.queryByTestId("note-view")).toBeNull();
  });

  it("highlight chưa có ghi chú mở thẳng ô nhập", async () => {
    render(<NoteCard anchor={anchor} quote="BERT" color="yellow" tools={tools()} onSave={() => null} onClose={vi.fn()} />);
    expect(await screen.findByLabelText("Nội dung ghi chú")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Sửa ghi chú" })).toBeNull();
  });

  it("đổi màu áp ngay qua onColor; ghi chú chưa đổi thì không lưu được; Cmd+Enter lưu chữ mới", async () => {
    const onSave = vi.fn(async () => null);
    const onColor = vi.fn();
    render(
      <NoteCard
        anchor={anchor}
        quote="BERT"
        color="blue"
        initial="cũ"
        tools={tools()}
        onColor={onColor}
        onSave={onSave}
        onClose={vi.fn()}
      />,
    );
    const card = await screen.findByRole("dialog", { name: "Highlight" });
    const group = within(card).getByRole("group", { name: "Màu highlight" });
    expect(
      within(group)
        .getAllByRole("button")
        .map((b) => b.getAttribute("aria-label")),
    ).toEqual(["Ý chính (vàng)", "Cần xem lại (xanh dương)", "Dịch sai (đỏ)", "Ghi nhớ (xanh lá)"]);
    expect(screen.getByRole("button", { name: "Cần xem lại (xanh dương)" }).getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Ghi nhớ (xanh lá)" }));
    expect(onColor).toHaveBeenCalledWith("green");
    expect(onSave).not.toHaveBeenCalled();
    expect(screen.queryByLabelText("Nội dung ghi chú")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Sửa ghi chú" }));
    const box = screen.getByLabelText("Nội dung ghi chú") as HTMLTextAreaElement;
    expect(box.value).toBe("cũ");
    expect((screen.getByRole("button", { name: "Lưu ghi chú" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(box, { target: { value: "mới" } });
    await act(async () => fireEvent.keyDown(box, { key: "Enter", metaKey: true }));
    expect(onSave).toHaveBeenCalledWith("mới", "green");
  });

  it("Sao chép, Giải thích, Hỏi, Mở trong tab Ghi chú, Bỏ highlight gọi đúng; Sửa bản dịch chỉ khi được cấp, khóa thì nêu lý do", async () => {
    const t = tools();
    const { rerender } = render(<NoteCard anchor={anchor} quote="BERT" color="yellow" tools={t} onSave={() => null} onClose={vi.fn()} />);
    await screen.findByRole("dialog");
    expect(screen.queryByRole("button", { name: "Sửa bản dịch" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Sao chép" }));
    fireEvent.click(screen.getByRole("button", { name: "Giải thích" }));
    fireEvent.click(screen.getByRole("button", { name: "Hỏi" }));
    fireEvent.click(screen.getByRole("button", { name: "Mở trong tab Ghi chú" }));
    fireEvent.click(screen.getByRole("button", { name: "Bỏ highlight" }));
    for (const fn of [t.onCopy, t.onExplain, t.onAsk, t.onOpenNotes, t.onRemove]) expect(fn).toHaveBeenCalledTimes(1);
    const onEdit = vi.fn();
    rerender(
      <NoteCard
        anchor={anchor}
        quote="BERT"
        color="yellow"
        tools={{ ...t, edit: { blocked: "Lõi đang dịch", onEdit } }}
        onSave={() => null}
        onClose={vi.fn()}
      />,
    );
    const edit = screen.getByRole("button", { name: "Sửa bản dịch" }) as HTMLButtonElement;
    expect(edit.disabled).toBe(true);
    expect(edit.title).toBe("Lõi đang dịch");
  });

  it("Esc đóng thẻ, bấm ra ngoài thì không", async () => {
    const onClose = vi.fn();
    render(<NoteCard anchor={anchor} quote="BERT" color="yellow" tools={tools()} onSave={() => null} onClose={onClose} />);
    await screen.findByRole("dialog");
    fireEvent.pointerDown(document.body);
    fireEvent.mouseDown(document.body);
    expect(onClose).not.toHaveBeenCalled();
    esc();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("cửa sổ ≤560px: thẻ là ngăn kéo từ đáy, mang pt-ui", async () => {
    vi.spyOn(window, "matchMedia").mockImplementation(
      (query: string) =>
        ({
          matches: query.includes("559"),
          media: query,
          addEventListener: () => undefined,
          removeEventListener: () => undefined,
        }) as unknown as MediaQueryList,
    );
    render(<NoteCard anchor={anchor} quote="BERT" color="yellow" tools={tools()} onSave={() => null} onClose={vi.fn()} />);
    expect(await screen.findByRole("button", { name: "Bỏ highlight" })).toBeTruthy();
    expect(document.querySelector('[data-slot="drawer-popup"]')).not.toBeNull();
    expect(document.querySelector('[data-slot="popover-content"]')).toBeNull();
    expect(screen.getByRole("button", { name: "Bỏ highlight" }).closest(".pt-ui")).not.toBeNull();
  });
});
