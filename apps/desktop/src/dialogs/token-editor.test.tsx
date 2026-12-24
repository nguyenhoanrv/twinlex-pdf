// @vitest-environment happy-dom

import { undo } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { act, cleanup, render, screen } from "@testing-library/react";
import { createRef, StrictMode, useState } from "react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { ESC_OWNERS } from "../reader/use-reading";
import { TokenEditor, type TokenEditorHandle, tokenLabel } from "./token-editor";
import { stubRangeLayout } from "./token-editor-test-utils";

beforeAll(stubRangeLayout);

afterEach(cleanup);

const doc = () => document.querySelector(".cm-content") as HTMLElement;
const viewOf = () => EditorView.findFromDOM(document.querySelector(".cm-editor") as HTMLElement)!;

function Harness({
  initial,
  onChange,
  handle,
}: {
  initial: string;
  onChange?: (v: string) => void;
  handle?: React.Ref<TokenEditorHandle>;
}) {
  const [value, setValue] = useState(initial);
  return (
    <>
      <span id="lbl">Bản dịch</span>
      <TokenEditor
        value={value}
        labelledBy="lbl"
        ref={handle}
        onChange={(v) => {
          setValue(v);
          onChange?.(v);
        }}
      />
      <output aria-label="giá trị">{value}</output>
    </>
  );
}

describe("tokenLabel", () => {
  it("nhãn ngắn cho từng loại thẻ, thẻ lạ hiện chữ thô", () => {
    expect(tokenLabel("{v1}")).toBe("ƒ1");
    expect(tokenLabel("{12}")).toBe("ƒ12");
    expect(tokenLabel("<b>")).toBe("B");
    expect(tokenLabel("</b>")).toBe("/B");
    expect(tokenLabel("<style id='2'>")).toBe("kiểu 2");
    expect(tokenLabel("</style>")).toBe("/kiểu");
    expect(tokenLabel("[[x]]")).toBe("[[x]]");
    expect(tokenLabel("%%một chuỗi rất dài vượt giới hạn%%").endsWith("…")).toBe(true);
    expect(tokenLabel("<a\n  b>")).toBe("<a b>"); // a tag spanning several lines: single-line label
  });
});

describe("TokenEditor", () => {
  it("dựng được trong happy-dom: ô có vai trò textbox, tên từ aria-labelledby, thẻ thành chip, chuỗi thô vẫn là giá trị", () => {
    render(<Harness initial="Giá trị {v1} <b>đậm</b> xong" />);
    const box = screen.getByRole("textbox", { name: "Bản dịch" });
    expect(box.getAttribute("aria-multiline")).toBe("true");
    expect([...document.querySelectorAll(".cm-token")].map((c) => c.textContent)).toEqual(["ƒ1", "B", "/B"]);
    expect([...document.querySelectorAll(".cm-token")].map((c) => (c as HTMLElement).dataset.token)).toEqual(["{v1}", "<b>", "</b>"]);
    expect(viewOf().state.doc.toString()).toBe("Giá trị {v1} <b>đậm</b> xong");
  });

  it("chữ giữa <b> và </b> có lớp đậm; <b> không đóng thì không đậm", () => {
    render(<Harness initial="a <b>đậm</b> b" />);
    expect(document.querySelector(".font-bold")?.textContent).toBe("đậm");
    cleanup();
    render(<Harness initial="a <b>chưa đóng" />);
    expect(document.querySelector(".font-bold")).toBeNull();
  });

  it("gõ thì báo onChange đúng chuỗi thô; giá trị từ ngoài vào không báo ngược (không vòng lặp)", () => {
    const onChange = vi.fn();
    render(<Harness initial="Xin {v1}" onChange={onChange} />);
    act(() => viewOf().dispatch({ changes: { from: 0, to: 0, insert: "A " } }));
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenLastCalledWith("A Xin {v1}");
    expect(screen.getByLabelText("giá trị").textContent).toBe("A Xin {v1}");
    expect(viewOf().state.doc.toString()).toBe("A Xin {v1}");
  });

  it("insert() chèn đúng chỗ con trỏ và đặt con trỏ sau chữ chèn", () => {
    const handle = createRef<TokenEditorHandle>();
    render(<Harness initial="ab" handle={handle} />);
    act(() => viewOf().dispatch({ selection: { anchor: 1 } }));
    act(() => handle.current!.insert("{v1}"));
    expect(viewOf().state.doc.toString()).toBe("a{v1}b");
    expect(viewOf().state.selection.main.head).toBe(5);
    expect(screen.getByLabelText("giá trị").textContent).toBe("a{v1}b");
  });

  it("chip là khối nguyên: con trỏ nhảy qua, Backspace xóa cả chip", () => {
    render(<Harness initial="a{v1}b" />);
    const v = viewOf();
    act(() => v.dispatch({ selection: { anchor: 5 } }));
    // CodeMirror's deleteCharBackward respects atomicRanges
    const ev = new KeyboardEvent("keydown", { key: "Backspace", bubbles: true, cancelable: true });
    act(() => {
      doc().dispatchEvent(ev);
    });
    expect(v.state.doc.toString()).toBe("ab");
  });

  it("Cmd+Enter không bị bắt: nổi bọt lên và không chèn dòng trống", () => {
    const onKey = vi.fn();
    render(
      <div onKeyDown={onKey}>
        <Harness initial="ab" />
      </div>,
    );
    const ev = new KeyboardEvent("keydown", { key: "Enter", metaKey: true, bubbles: true, cancelable: true });
    act(() => {
      doc().dispatchEvent(ev);
    });
    expect(onKey).toHaveBeenCalled();
    expect(viewOf().state.doc.toString()).toBe("ab");
  });

  describe("edge case", () => {
    const chips = () => [...document.querySelectorAll(".cm-token")].map((c) => (c as HTMLElement).dataset.token);
    const key = (init: KeyboardEventInit) => {
      const ev = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
      act(() => {
        doc().dispatchEvent(ev);
      });
      return ev;
    };

    it("giá trị rỗng, chỉ có khoảng trắng, và rất dài đều dựng được", () => {
      render(<Harness initial="" />);
      expect(viewOf().state.doc.length).toBe(0);
      expect(chips()).toEqual([]);
      cleanup();
      render(<Harness initial={"   "} />);
      expect(viewOf().state.doc.toString()).toBe("   ");
      cleanup();
      const long = Array.from({ length: 400 }, (_, i) => `từ${i} {v${i}}`).join(" ");
      render(<Harness initial={long} />);
      expect(chips()).toHaveLength(400);
      expect(viewOf().state.doc.toString()).toBe(long);
    });

    it("thẻ kéo qua nhiều dòng (`<` … `>` ở hai dòng) không làm editor ném lỗi và vẫn là một chip", () => {
      const text = "a < b\nvà c > d";
      render(<Harness initial={text} />);
      expect(chips()).toEqual(["< b\nvà c >"]);
      expect(viewOf().state.doc.toString()).toBe(text);
    });

    it("các thẻ đứng sát nhau, thẻ rỗng, và chuỗi chỉ toàn thẻ", () => {
      render(<Harness initial="{v1}{v2}<b></b>" />);
      expect(chips()).toEqual(["{v1}", "{v2}", "<b>", "</b>"]);
      expect(document.querySelector(".font-bold")).toBeNull(); // empty <b></b>: nothing to make bold
    });

    it("<b> lồng nhau ghép theo ngăn xếp; </b> thừa hay <b> không đóng thì bỏ qua", () => {
      render(<Harness initial="</b>x <b>a <b>b</b> c</b> d <b>e" />);
      const bolds = [...document.querySelectorAll(".font-bold")].map((e) => e.textContent);
      // outer range ("a " … chip … " c", textContent includes the chip label) and inner range ("b")
      expect(bolds.some((t) => t?.startsWith("a ") && t.endsWith(" c"))).toBe(true);
      expect(bolds).toContain("b");
      expect(bolds).toHaveLength(2);
      expect(bolds.some((t) => t?.includes("x") || t?.includes(" d"))).toBe(false);
    });

    it("chữ có ký tự ngoài BMP (emoji) đứng trước thẻ: vị trí chip vẫn đúng", () => {
      render(<Harness initial="😀 {v1} 😀" />);
      expect(chips()).toEqual(["{v1}"]);
      const v = viewOf();
      act(() => v.dispatch({ selection: { anchor: v.state.doc.toString().indexOf("{v1}") + 4 } }));
      key({ key: "Backspace" });
      expect(v.state.doc.toString()).toBe("😀  😀");
    });

    it("xuống dòng kiểu Windows trong giá trị không gây vòng lặp onChange", () => {
      const onChange = vi.fn();
      render(<Harness initial={"a\r\nb"} onChange={onChange} />);
      expect(onChange).not.toHaveBeenCalled();
      expect(viewOf().state.doc.lines).toBe(2);
    });

    it("giá trị đổi từ ngoài (khôi phục) cập nhật chip; đổi sang cùng giá trị thì không dispatch lại", () => {
      const onChange = vi.fn();
      const { rerender } = render(<TokenEditor value="a {v1}" onChange={onChange} />);
      rerender(<TokenEditor value="b {v2} {v3}" onChange={onChange} />);
      expect(viewOf().state.doc.toString()).toBe("b {v2} {v3}");
      expect(chips()).toEqual(["{v2}", "{v3}"]);
      expect(onChange).not.toHaveBeenCalled();
      const before = viewOf().state;
      rerender(<TokenEditor value="b {v2} {v3}" onChange={onChange} />);
      expect(viewOf().state).toBe(before);
    });

    it("Ctrl+Z hoàn tác một lần chèn; thao tác của người dùng báo onChange", () => {
      const handle = createRef<TokenEditorHandle>();
      const onChange = vi.fn();
      render(<Harness initial="ab" handle={handle} onChange={onChange} />);
      act(() => handle.current!.insert("{v1}"));
      expect(viewOf().state.doc.toString()).toBe("{v1}ab");
      act(() => {
        undo(viewOf());
      });
      expect(viewOf().state.doc.toString()).toBe("ab");
      expect(onChange).toHaveBeenLastCalledWith("ab");
    });

    it("Esc nổi bọt lên và không bị chặn, kể cả khi đang bôi chữ; ô nằm trong ESC_OWNERS", () => {
      const onKey = vi.fn();
      render(
        <div onKeyDown={onKey}>
          <Harness initial="abc" />
        </div>,
      );
      act(() => viewOf().dispatch({ selection: { anchor: 0, head: 2 } }));
      const ev = key({ key: "Escape" });
      expect(onKey).toHaveBeenCalled();
      expect(ev.defaultPrevented).toBe(false);
      expect(viewOf().state.selection.main.empty).toBe(false); // the selection in the box is intact
      expect(doc().closest(ESC_OWNERS)).not.toBeNull();
    });

    it("Enter thường xuống dòng; Tab không bị chặn (rời ô bằng bàn phím được)", () => {
      render(<Harness initial="ab" />);
      act(() => viewOf().dispatch({ selection: { anchor: 1 } }));
      key({ key: "Enter" });
      expect(viewOf().state.doc.toString()).toBe("a\nb");
      const tab = key({ key: "Tab" });
      expect(tab.defaultPrevented).toBe(false);
    });

    it("StrictMode (effect chạy hai lần) chỉ có một editor; gỡ ra thì dọn sạch", () => {
      const { unmount } = render(
        <StrictMode>
          <Harness initial="x {v1}" />
        </StrictMode>,
      );
      expect(document.querySelectorAll(".cm-editor")).toHaveLength(1);
      expect(chips()).toEqual(["{v1}"]);
      unmount();
      expect(document.querySelectorAll(".cm-editor")).toHaveLength(0);
    });

    it("invalid và labelledBy đổi được sau khi dựng; autoFocus lấy focus", () => {
      const { rerender } = render(<TokenEditor value="a" onChange={() => {}} labelledBy="x" autoFocus />);
      expect(doc().getAttribute("aria-labelledby")).toBe("x");
      expect(doc().getAttribute("aria-invalid")).toBeNull();
      expect(doc().contains(document.activeElement) || document.activeElement === doc()).toBe(true);
      rerender(<TokenEditor value="a" onChange={() => {}} labelledBy="y" invalid />);
      expect(doc().getAttribute("aria-labelledby")).toBe("y");
      expect(doc().getAttribute("aria-invalid")).toBe("true");
    });

    it("known: chỉ thẻ trong tập mới thành chip; `<` gõ tay rồi `>` ở sau không gói chữ vào chip", () => {
      render(<TokenEditor value="nếu x < y thì <b>đậm</b>" onChange={() => {}} known={["<b>", "</b>"]} />);
      expect(chips()).toEqual(["</b>"]); // `< y thì <b>` matches the tag rule but is not a valid tag: shown verbatim
      expect(doc().textContent).toContain("nếu x < y thì <b>đậm");
    });

    it("known đổi (sang đoạn khác) thì chip dựng lại theo tập mới", () => {
      const { rerender } = render(<TokenEditor value="a {v1} <b>x</b>" onChange={() => {}} known={["{v1}"]} />);
      expect(chips()).toEqual(["{v1}"]);
      rerender(<TokenEditor value="a {v1} <b>x</b>" onChange={() => {}} known={["{v1}", "<b>", "</b>"]} />);
      expect(chips()).toEqual(["{v1}", "<b>", "</b>"]);
    });
  });
});
