// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Floating, FloatingCard } from "../reader/floating/floating";
import { escapeStep, plainKeyFor, type ShortcutHandlers, shortcutFor, soloKeyFor, useShortcuts } from "./shortcuts";

afterEach(cleanup);

const noop = () => undefined;

/** Fake shell state: Focus, cheat sheet open count, current page, number of Esc presses reaching the listener. */
function Harness({ children }: { children?: React.ReactNode }) {
  const [focus, setFocus] = useState(false);
  const [help, setHelp] = useState(0);
  const [page, setPage] = useState(5);
  const [esc, setEsc] = useState(0);
  const [solo, setSolo] = useState("both");
  const [fit, setFit] = useState(0);
  const handlers: ShortcutHandlers = {
    open: noop,
    settings: noop,
    find: noop,
    findNext: noop,
    findPrev: noop,
    zoomIn: noop,
    zoomOut: noop,
    zoomFit: () => setFit((n) => n + 1),
    sidebar: noop,
    help: () => setHelp((n) => n + 1),
    palette: () => undefined,
    save: () => undefined,
    nextPage: () => setPage((p) => p + 1),
    prevPage: () => setPage((p) => p - 1),
    focus: () => setFocus((on) => !on),
    soloSource: () => setSolo((s) => (s === "src" ? "both" : "src")),
    soloTranslation: () => setSolo((s) => (s === "dst" ? "both" : "dst")),
    bothPanes: () => setSolo("both"),
    escape: () => {
      setEsc((n) => n + 1);
      setFocus(false);
    },
  };
  useShortcuts(handlers);
  return (
    <div>
      <output data-testid="state">{`focus=${focus} help=${help} page=${page} esc=${esc} solo=${solo} fit=${fit}`}</output>
      <textarea aria-label="ghi chú" />
      {/* CodeMirror's editor is a contenteditable div */}
      <div className="cm-content" contentEditable suppressContentEditableWarning role="textbox" aria-label="bản dịch">
        đoạn
      </div>
      <button type="button">nút</button>
      {children}
    </div>
  );
}

const state = () => screen.getByTestId("state").textContent;
const key = (target: Element, init: KeyboardEventInit) => act(() => void fireEvent.keyDown(target, init));

describe("phím tắt", () => {
  it("F bật tắt Tập trung, Esc thoát, ⌘/ và ? mở bảng tra, mũi tên và Space lật trang", () => {
    render(<Harness />);
    key(document.body, { key: "f" });
    expect(state()).toContain("focus=true");
    key(document.body, { key: "Escape" });
    expect(state()).toContain("focus=false");
    key(document.body, { key: "/", metaKey: true });
    key(document.body, { key: "?", shiftKey: true });
    expect(state()).toContain("help=2");
    key(document.body, { key: "ArrowRight" });
    key(document.body, { key: " " });
    key(document.body, { key: "PageDown" });
    key(document.body, { key: "ArrowLeft" });
    key(document.body, { key: " ", shiftKey: true });
    expect(state()).toContain("page=6");
  });

  it("gõ f, Space, mũi tên trong textarea và ô CodeMirror không đổi trạng thái", () => {
    render(<Harness />);
    for (const target of [screen.getByLabelText("ghi chú"), screen.getByRole("textbox", { name: "bản dịch" })]) {
      for (const k of ["f", " ", "ArrowRight", "ArrowLeft", "?"]) key(target, { key: k });
    }
    expect(state()).toBe("focus=false help=0 page=5 esc=0 solo=both fit=0");
  });

  it("đang soạn chữ bằng bộ gõ (Telex), có Alt, hay Space trên nút: bỏ qua", () => {
    render(<Harness />);
    key(document.body, { key: "f", isComposing: true });
    key(document.body, { key: "Process" });
    key(document.body, { key: "f", altKey: true });
    key(screen.getByRole("button", { name: "nút" }), { key: " " });
    expect(state()).toBe("focus=false help=0 page=5 esc=0 solo=both fit=0");
  });

  it("Esc trong ô nhập thuộc về ô đó, không tới bộ nghe toàn cục", () => {
    render(<Harness />);
    key(screen.getByLabelText("ghi chú"), { key: "Escape" });
    expect(state()).toContain("esc=0");
  });

  it("có hộp thoại mở thì phím không có ⌘ bị bỏ qua", async () => {
    render(
      <Harness>
        <Dialog open>
          <DialogContent>
            <DialogTitle>hộp thoại</DialogTitle>
          </DialogContent>
        </Dialog>
      </Harness>,
    );
    await screen.findByRole("dialog");
    key(document.body, { key: "f" });
    key(document.body, { key: "ArrowRight" });
    expect(state()).toContain("focus=false");
    expect(state()).toContain("page=5");
  });

  it("Esc vẫn tới bộ nghe toàn cục khi một thanh nổi và một thẻ nổi đang mở; thẻ đóng đúng một lần", async () => {
    const onClose = vi.fn();
    render(
      <Harness>
        <Floating anchor={{ top: 100, bottom: 120, left: 100, right: 160 }}>nội dung</Floating>
        <FloatingCard anchor={{ top: 300, bottom: 320, left: 100, right: 160 }} label="thẻ" title="thẻ" onClose={onClose}>
          thân thẻ
        </FloatingCard>
      </Harness>,
    );
    await screen.findByText("nội dung");
    await screen.findByText("thân thẻ");
    key(document.body, { key: "f" });
    expect(state()).toContain("focus=true");
    key(document.body, { key: "Escape" });
    expect(state()).toContain("esc=1");
    expect(state()).toContain("focus=false");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("⇧⌘1, ⇧⌘2 bật tắt xem riêng một bên, ⇧⌘0 về hai khung; xét phím vật lý nên ⇧⌘0 không thành ⌘0", () => {
    render(<Harness />);
    key(document.body, { key: "!", code: "Digit1", metaKey: true, shiftKey: true });
    expect(state()).toContain("solo=src");
    key(document.body, { key: "!", code: "Digit1", metaKey: true, shiftKey: true });
    expect(state()).toContain("solo=both");
    key(document.body, { key: "@", code: "Digit2", metaKey: true, shiftKey: true });
    expect(state()).toContain("solo=dst");
    key(document.body, { key: "!", code: "Digit1", ctrlKey: true, shiftKey: true });
    expect(state()).toContain("solo=src");
    // keyboards that type digits with Shift: key is "0" with Shift held, which still means back to two panes, not fit to pane
    key(document.body, { key: "0", code: "Digit0", metaKey: true, shiftKey: true });
    expect(state()).toContain("solo=both");
    expect(state()).toContain("fit=0");
    key(document.body, { key: "0", code: "Digit0", metaKey: true });
    expect(state()).toContain("fit=1");
  });

  it("⇧⌘1, ⇧⌘2, ⇧⌘0 bị bỏ qua khi đang gõ, bộ gõ đang soạn hay có hộp thoại mở", async () => {
    const { rerender } = render(<Harness />);
    for (const target of [screen.getByLabelText("ghi chú"), screen.getByRole("textbox", { name: "bản dịch" })]) {
      key(target, { key: "!", code: "Digit1", metaKey: true, shiftKey: true });
      key(target, { key: "@", code: "Digit2", metaKey: true, shiftKey: true });
    }
    key(document.body, { key: "!", code: "Digit1", metaKey: true, shiftKey: true, isComposing: true });
    expect(state()).toContain("solo=both");
    rerender(
      <Harness>
        <Dialog open>
          <DialogContent>
            <DialogTitle>hộp thoại</DialogTitle>
          </DialogContent>
        </Dialog>
      </Harness>,
    );
    await screen.findByRole("dialog");
    key(document.body, { key: "@", code: "Digit2", metaKey: true, shiftKey: true });
    expect(state()).toContain("solo=both");
  });

  it("Esc: thanh nổi trước, rồi Tập trung, rồi về hai khung", () => {
    expect(escapeStep({ floatingOpen: true, focus: true, solo: true })).toBeNull();
    expect(escapeStep({ floatingOpen: false, focus: true, solo: true })).toBe("focus");
    expect(escapeStep({ floatingOpen: false, focus: false, solo: true })).toBe("solo");
    expect(escapeStep({ floatingOpen: false, focus: false, solo: false })).toBeNull();
  });

  it("ánh xạ tổ hợp có ⌘ và phím thường", () => {
    const k = (key: string, extra: Partial<KeyboardEvent> = {}) => ({
      key,
      metaKey: true,
      ctrlKey: false,
      shiftKey: false,
      altKey: false,
      ...extra,
    });
    expect(shortcutFor(k("\\"))).toBe("sidebar");
    expect(shortcutFor(k("/"))).toBe("help");
    expect(shortcutFor(k("\\", { metaKey: false }))).toBeNull();
    const s = (code: string, extra: Partial<KeyboardEvent> = {}) => ({ ...k("", extra), code, shiftKey: true, ...extra });
    expect(soloKeyFor(s("Digit1"))).toBe("soloSource");
    expect(soloKeyFor(s("Digit2"))).toBe("soloTranslation");
    expect(soloKeyFor(s("Digit0"))).toBe("bothPanes");
    expect(soloKeyFor(s("Digit1", { shiftKey: false }))).toBeNull();
    expect(soloKeyFor(s("Digit1", { altKey: true }))).toBeNull();
    expect(soloKeyFor(s("Digit1", { metaKey: false }))).toBeNull();
    expect(soloKeyFor(s("Digit3"))).toBeNull();
    const p = (key: string, extra: Partial<KeyboardEvent> = {}) => ({
      key,
      metaKey: false,
      ctrlKey: false,
      shiftKey: false,
      altKey: false,
      isComposing: false,
      ...extra,
    });
    expect(plainKeyFor(p("PageUp"))).toBe("prevPage");
    expect(plainKeyFor(p("F", { shiftKey: true }))).toBeNull();
    expect(plainKeyFor(p("f", { ctrlKey: true }))).toBeNull();
  });
});
