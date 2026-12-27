// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { type Dispatch, useReducer } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-fs", () => ({ readTextFile: vi.fn(async () => "source,target\r\n") }));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
vi.mock("../../library/doc-cover", () => ({ CANVAS_MAX_BYTES: 1 << 25, COVER_TIMEOUT_MS: 15_000, covers: { peek: () => undefined } }));

import { NotesStore } from "../../state/notes";
import { type Action, type AppState, DispatchContext, initialState, reducer, StateContext } from "../../state/store";
import { settle } from "../../test/fake-assist";
import type { Highlight } from "../../translate/sidecar";
import { Sidebar, type SidebarProps } from "./sidebar";
import { translationOf } from "./test-utils";

let width = 1400;
/** matchMedia driven by a fake window width (only the two min-width / max-width forms the sidebar uses). */
function stubWidth(w: number) {
  width = w;
  vi.stubGlobal("matchMedia", (query: string) => {
    const m = /\((min|max)-width: (\d+)px\)/.exec(query);
    const matches = m ? (m[1] === "min" ? width >= Number(m[2]) : width <= Number(m[2])) : false;
    return { matches, media: query, addEventListener: () => undefined, removeEventListener: () => undefined };
  });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

let dispatchRef: Dispatch<Action> = () => undefined;

function Harness({ start, props }: { start: Partial<AppState>; props: Partial<SidebarProps> }) {
  const [state, dispatch] = useReducer(reducer, { ...initialState, doc: { path: "/a/b.pdf" }, ...start });
  dispatchRef = dispatch;
  return (
    <StateContext.Provider value={state}>
      <DispatchContext.Provider value={dispatch}>
        <Sidebar
          reader={null}
          notes={null}
          chat={null}
          glossary={null}
          rejected={new Map()}
          edited={[]}
          pagesSide="left"
          hidden={false}
          onExport={vi.fn(async () => null)}
          onOpenExported={vi.fn(async () => undefined)}
          onTranslate={vi.fn()}
          onTranslatePage={vi.fn()}
          onRetry={vi.fn()}
          onEditNote={vi.fn()}
          loadReview={async () => []}
          {...props}
        />
      </DispatchContext.Provider>
    </StateContext.Provider>
  );
}

const show = async (start: Partial<AppState> = {}, props: Partial<SidebarProps> = {}) => {
  render(<Harness start={start} props={props} />);
  await act(() => settle());
};

const hl = (id: string): Highlight => ({
  id,
  paragraph_id: "p",
  side: "dst",
  page: 1,
  color: "yellow",
  rects: [],
  text: "t",
  offset: 0,
  created_at: "",
});

describe("thanh bên", () => {
  it("cột icon hai nhóm, bảy tab theo thứ tự, số highlight trong nhãn tab Ghi chú; bảng đang mở thì giữ nguyên khi cửa sổ rộng", async () => {
    stubWidth(1400);
    const notes = new NotesStore("/a/b-vi", () => undefined, {
      load: async () => ({ version: 2, highlights: [hl("a"), hl("b")] }),
      save: async () => undefined,
    });
    await notes.load();
    await show({ sidebar: { open: true, tab: "outline" }, translation: translationOf() }, { notes });
    const rail = screen.getByRole("tablist", { name: "Công cụ" });
    expect(rail.getAttribute("aria-orientation")).toBe("vertical");
    const tabs = within(rail).getAllByRole("tab");
    expect(tabs.map((t) => t.getAttribute("aria-label"))).toEqual([
      "Mục lục",
      "Tìm trong tài liệu",
      "Ảnh các trang",
      "Thông tin bản dịch",
      "Thuật ngữ",
      "Highlight và ghi chú, 2 mục",
      "Hỏi AI",
    ]);
    // the icons stay bare: the count is in the label only
    expect(tabs[5].textContent).toBe("");
    // the divider sits between the Reading group and the Working group
    expect(tabs[2].nextElementSibling?.getAttribute("aria-hidden")).toBe("true");
    expect(screen.getByRole("heading", { name: "Mục lục" })).toBeTruthy();
    fireEvent.click(tabs[3]);
    expect(screen.getByRole("heading", { name: "Bản dịch" })).toBeTruthy();
    expect(screen.getByRole("complementary", { name: "Thanh bên" })).toBeTruthy();
  });

  it("mũi tên chuyển tab", async () => {
    stubWidth(1400);
    await show({ sidebar: { open: true, tab: "outline" }, translation: translationOf() });
    const tabs = screen.getAllByRole("tab");
    tabs[0].focus();
    fireEvent.keyDown(tabs[0], { key: "ArrowDown" });
    await act(() => settle());
    expect(screen.getByRole("heading", { name: "Tìm trong tài liệu" })).toBeTruthy();
  });

  it("cửa sổ hẹp: mở tài liệu thì bảng đang mở được đóng lại", async () => {
    stubWidth(880);
    await show({ sidebar: { open: true, tab: "outline" } });
    expect(screen.queryByRole("tabpanel")).toBeNull();
    expect(screen.getByRole("tablist", { name: "Công cụ" })).toBeTruthy();
  });

  it("≤900px: mở ra là sheet phủ lên trang, đóng sheet thì đóng thanh bên", async () => {
    stubWidth(880);
    await show();
    expect(screen.queryByRole("tabpanel")).toBeNull();
    act(() => dispatchRef({ type: "set_sidebar", open: true }));
    await act(() => settle());
    const sheet = screen.getByRole("dialog");
    expect(sheet.getAttribute("data-slot")).toBe("sheet-content");
    expect(within(sheet).getByRole("tabpanel")).toBeTruthy();
    fireEvent.keyDown(sheet, { key: "Escape" });
    await act(() => settle());
    expect(screen.queryByRole("tabpanel")).toBeNull();
  });

  it("cột công cụ luôn hiện: bấm mục đang mở thì đóng bảng, bấm lại thì mở", async () => {
    stubWidth(1400);
    await show({ sidebar: { open: true, tab: "outline" } });
    fireEvent.click(screen.getByRole("tab", { name: "Mục lục" }));
    expect(screen.queryByRole("tabpanel")).toBeNull();
    fireEvent.click(screen.getByRole("tab", { name: "Mục lục" }));
    expect(screen.getByRole("tabpanel")).toBeTruthy();
  });

  it("bấm chuột sang mục khác khi nút nhận focus trước click (Windows): bảng đổi mục, không đóng", async () => {
    stubWidth(1400);
    await show({ sidebar: { open: true, tab: "outline" } });
    const other = screen.getByRole("tab", { name: "Thuật ngữ" });
    fireEvent.pointerDown(other, { pointerType: "mouse" });
    act(() => other.focus());
    fireEvent.click(other);
    await act(() => settle());
    expect(screen.getByRole("tabpanel")).toBeTruthy();
    expect(other.getAttribute("aria-selected")).toBe("true");
  });

  it("bài chưa dịch đang ở tab cần bản dịch: chuyển sang Mục lục; bấm lại tab đó thì thấy lời giải thích", async () => {
    stubWidth(1400);
    await show({ sidebar: { open: true, tab: "notes" } });
    expect(screen.getByRole("heading", { name: "Mục lục" })).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: "Thuật ngữ" }));
    expect(screen.getByText(/Dịch tài liệu để có bảng thuật ngữ/)).toBeTruthy();
  });

  it("chế độ Tập trung: không vẽ gì", async () => {
    stubWidth(1400);
    await show({}, { hidden: true });
    expect(screen.queryByRole("tablist")).toBeNull();
  });
});
