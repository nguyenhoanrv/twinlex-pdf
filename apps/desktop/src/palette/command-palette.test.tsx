// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { RecentView } from "../translate/client";
import type { SearchHit } from "../translate/library-api";
import { CommandPalette } from "./command-palette";
import { commandsOf } from "./commands";

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  Element.prototype.scrollIntoView ??= () => {};
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const recent = {
  pdf: "/a/sparse.pdf",
  out_dir: "/a/sparse-vi",
  title: "Sparse routing",
  title_vi: "Định tuyến thưa",
  pdf_exists: true,
  outputs_exist: false,
  status: "new",
  total_pages: null,
  pages: null,
} as unknown as RecentView;
const hit: SearchHit = { pdf: recent.pdf, page: 4, paragraph_id: "p9", side: "dst", before: "một ", hit: "bộ định tuyến", after: " nhỏ" };
const loader = { load: async () => ({ status: "failed" as const }), peek: () => undefined };

function setup(search = vi.fn(async () => [hit])) {
  const props = { onClose: vi.fn(), onOpenDoc: vi.fn(), onOpenHit: vi.fn() };
  const go = vi.fn();
  const commands = commandsOf({
    dark: false,
    go,
    openPdf: vi.fn(),
    settings: vi.fn(),
    theme: vi.fn(),
    shortcuts: vi.fn(),
    reader: null,
  });
  render(<CommandPalette open recents={[recent]} commands={commands} search={search} loader={loader} {...props} />);
  const type = (value: string) => fireEvent.change(screen.getByRole("combobox"), { target: { value } });
  return { ...props, go, search, type };
}

describe("bảng lệnh ⌘K", () => {
  it("lọc bài và lệnh, gõ không dấu vẫn thấy", () => {
    const { type, onOpenDoc, onClose } = setup();
    expect(screen.getByText("Chuyển sang giao diện tối")).toBeTruthy();
    type("dinh tuyen");
    expect(screen.queryByText("Chuyển sang giao diện tối")).toBeNull();
    fireEvent.click(screen.getByText("Định tuyến thưa", { selector: "span" }));
    expect(onClose).toHaveBeenCalled();
    expect(onOpenDoc).toHaveBeenCalledWith(recent.pdf);
  });

  it("tìm trong nội dung sau 3 ký tự, mở đúng đoạn", async () => {
    vi.useFakeTimers();
    const { type, search, onOpenHit } = setup();
    type("bộ");
    await act(async () => void (await vi.advanceTimersByTimeAsync(300)));
    expect(search).not.toHaveBeenCalled();
    type("bộ đ");
    await act(async () => void (await vi.advanceTimersByTimeAsync(300)));
    fireEvent.click(screen.getByText("bộ định tuyến"));
    expect(onOpenHit).toHaveBeenCalledWith(hit);
  });

  it("đi tới Sổ tay; không thấy gì thì nói rõ", () => {
    const { type, go } = setup();
    type("so tay");
    fireEvent.click(screen.getByRole("option", { name: "Sổ tay" }));
    expect(go).toHaveBeenCalledWith("notes");
    type("zzzz");
    expect(screen.getByText(/Không tìm thấy gì/)).toBeTruthy();
  });
});
