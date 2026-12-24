// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import guardCases from "../../../../packages/contracts/fixtures/override-guard-cases.json";
import { ParagraphMap } from "../pdf/parmap";
import { editProblem, numberDiff, REASON_NUMBERS, REASON_TOKENS, sameSourceCount } from "../state/edits";
import type { ParagraphRecord } from "../translate/sidecar";
import { EditParagraphDialog, explainProblem } from "./edit-paragraph-dialog";
import { editorText, moveCursor, stubRangeLayout, typeInEditor } from "./token-editor-test-utils";

beforeAll(stubRangeLayout);
afterEach(cleanup);

const p: ParagraphRecord = {
  id: "p2-04-abcdef",
  page: 2,
  kind: "body",
  src_box: [0.1, 0.1, 0.9, 0.2],
  dst_boxes: [[0.1, 0.1, 0.9, 0.2]],
  src_text: "The value • is 3.5 here",
  dst_text: "Giá trị • là 3,5 đây",
  source_key: "k1",
  src_raw: "The value {v1} is 3.5 <style id='2'>here</style>",
  dst_raw: "Giá trị {v1} là 3,5 <style id='2'>đây</style>",
};

function open(over: Partial<Parameters<typeof EditParagraphDialog>[0]> = {}) {
  const props = {
    paragraph: p,
    label: "Trang 2 · đoạn 4",
    current: null,
    rejected: null,
    locked: null,
    onSave: vi.fn(() => null),
    onRestore: vi.fn(),
    onClose: vi.fn(),
    ...over,
  };
  render(<EditParagraphDialog {...props} />);
  const save = screen.getByRole("button", { name: "Lưu chỗ sửa" }) as HTMLButtonElement;
  return { props, save };
}

describe("EditParagraphDialog", () => {
  it("chữ gốc chỉ đọc (src_text), ô sửa bắt đầu từ bản dịch thô dst_raw, placeholder hiện thành ô riêng", () => {
    const { save } = open();
    expect(screen.getByLabelText("Chữ gốc (chỉ đọc)").textContent).toBe(p.src_text);
    expect(screen.getByLabelText("Chữ gốc (chỉ đọc)").tagName).not.toBe("TEXTAREA");
    expect(editorText()).toBe(p.dst_raw);
    expect(save.disabled).toBe(true); // nothing changed yet
    // tags show as chips right inside the edit box (no separate preview block any more); the raw string is still the value
    expect(screen.getByRole("textbox", { name: "Bản dịch" })).toBeTruthy();
    expect([...document.querySelectorAll(".cm-token")].map((c) => (c as HTMLElement).dataset.token)).toEqual([
      "{v1}",
      "<style id='2'>",
      "</style>",
    ]);
    expect(screen.queryByLabelText("Xem trước")).toBeNull();
    expect(screen.getByLabelText("Placeholder và thẻ phải giữ").querySelectorAll("code")).toHaveLength(3);
    expect(screen.queryByRole("button", { name: "Về bản máy dịch" })).toBeNull();
  });

  it("sửa hợp lệ thì Lưu, đổi dấu thập phân cũng được", async () => {
    const { save, props } = open();
    typeInEditor("Giá trị {v1} bằng 3.5 <style id='2'>ở đây</style>");
    expect(save.disabled).toBe(false);
    fireEvent.click(save);
    await waitFor(() => expect(props.onSave).toHaveBeenCalledWith("Giá trị {v1} bằng 3.5 <style id='2'>ở đây</style>"));
    expect(props.onClose).toHaveBeenCalled();
  });

  it("xóa placeholder: cảnh báo nêu rõ cái thiếu, không cho lưu, bấm ô thiếu để chèn lại", () => {
    const { save, props } = open();
    typeInEditor("Giá trị là 3,5 <style id='2'>đây</style>");
    const alert = screen.getByRole("alert");
    expect(alert.textContent).toContain("{v1}");
    expect(alert.textContent).toContain("chưa lưu được");
    expect(save.disabled).toBe(true);
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Enter", metaKey: true });
    expect(props.onSave).not.toHaveBeenCalled();
    moveCursor(0);
    fireEvent.click(screen.getByRole("button", { name: "{v1} +" }));
    expect(editorText()).toBe("{v1}Giá trị là 3,5 <style id='2'>đây</style>");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(save.disabled).toBe(false);
  });

  it("đổi chữ số, thêm placeholder lạ, hay để trống: không cho lưu, có lý do", () => {
    const { save } = open();
    typeInEditor("Giá trị {v1} là 4 <style id='2'>đây</style>");
    expect(screen.getByRole("alert").textContent).toContain("Thiếu số 3.5 có trong bản gốc; có thêm số 4");
    expect(save.disabled).toBe(true);
    typeInEditor("Giá trị {v1} {v9} là 3,5 <style id='2'>đây</style>");
    expect(screen.getByRole("alert").textContent).toContain("{v9}");
    typeInEditor("   ");
    expect(screen.getByRole("alert").textContent).toContain("Bản dịch đang trống");
    expect(save.disabled).toBe(true);
  });

  it("đoạn đã sửa: mở bằng bản sửa, có Về bản máy dịch; lý do lần sửa trước bị từ chối hiện ra", () => {
    const current = { id: p.id, source_key: "k1", src_text: p.src_text, translation: "Bản sửa {v1} 3,5 <style id='2'>x</style>" };
    const { props } = open({ current, rejected: REASON_TOKENS });
    expect(editorText()).toBe(current.translation);
    expect(screen.getByText("Đã sửa tay")).toBeTruthy();
    expect(screen.getAllByRole("alert")[0].textContent).toContain(REASON_TOKENS);
    fireEvent.click(screen.getByRole("button", { name: "Về bản máy dịch" }));
    expect(props.onRestore).toHaveBeenCalled();
    expect(props.onClose).toHaveBeenCalled();
  });

  it("đang dựng lại: khóa Lưu và Về bản máy dịch, nêu lý do", () => {
    const current = { id: p.id, source_key: "k1", src_text: "", translation: "Bản sửa {v1} 3,5 <style id='2'>x</style>" };
    const { save } = open({ current, locked: "Lõi đang dựng lại" });
    typeInEditor("Khác {v1} 3,5 <style id='2'>x</style>");
    expect(save.disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Về bản máy dịch" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Lõi đang dựng lại")).toBeTruthy();
  });

  it("Lưu bị store từ chối thì giữ hộp thoại và báo lỗi; Esc và Hủy đóng mà không lưu; Cmd+Enter lưu", async () => {
    const { save, props } = open({ onSave: vi.fn(() => "Không lưu được bản sửa.") });
    typeInEditor("Giá trị {v1} bằng 3,5 <style id='2'>đây</style>");
    fireEvent.click(save);
    expect((await screen.findByRole("alert")).textContent).toContain("Không lưu được");
    expect(props.onClose).not.toHaveBeenCalled();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(props.onClose).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Hủy" }));
    expect(props.onClose).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Enter", metaKey: true });
    await waitFor(() => expect(props.onSave).toHaveBeenCalledTimes(2));
  });

  it("có onRebuild: Lưu và dựng lại lưu, đóng rồi dựng lại; Lưu chỗ sửa không dựng lại mà báo onSaved; Cmd+Enter là Lưu và dựng lại", async () => {
    const onRebuild = vi.fn();
    const props = {
      paragraph: p,
      label: "Trang 2 · đoạn 4",
      current: null,
      rejected: null,
      locked: null,
      onSave: vi.fn(() => null),
      onSaved: vi.fn(),
      onRestore: vi.fn(),
      onClose: vi.fn(),
      onRebuild,
    };
    const valid = "Giá trị {v1} bằng 3,5 <style id='2'>đây</style>";
    render(<EditParagraphDialog {...props} />);
    const both = screen.getByRole("button", { name: "Lưu và dựng lại" }) as HTMLButtonElement;
    expect(both.disabled).toBe(true);
    typeInEditor(valid);
    fireEvent.click(screen.getByRole("button", { name: "Lưu chỗ sửa" }));
    await waitFor(() => expect(props.onSave).toHaveBeenCalledWith(valid));
    expect(props.onClose).toHaveBeenCalledTimes(1);
    expect(props.onSaved).toHaveBeenCalledTimes(1);
    expect(onRebuild).not.toHaveBeenCalled();
    fireEvent.click(both);
    await waitFor(() => expect(onRebuild).toHaveBeenCalledTimes(1));
    expect(props.onSave).toHaveBeenCalledTimes(2);
    expect(props.onSaved).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Enter", metaKey: true });
    await waitFor(() => expect(onRebuild).toHaveBeenCalledTimes(2));
  });

  it("Lưu và dựng lại: lưu hỏng thì không dựng lại và giữ hộp thoại", async () => {
    const onRebuild = vi.fn();
    const onClose = vi.fn();
    render(
      <EditParagraphDialog
        paragraph={p}
        label="Trang 2 · đoạn 4"
        current={null}
        rejected={null}
        locked={null}
        onSave={() => "Không lưu được bản sửa."}
        onRestore={vi.fn()}
        onClose={onClose}
        onRebuild={onRebuild}
      />,
    );
    typeInEditor("Giá trị {v1} bằng 3,5 <style id='2'>đây</style>");
    fireEvent.click(screen.getByRole("button", { name: "Lưu và dựng lại" }));
    expect((await screen.findByRole("alert")).textContent).toContain("Không lưu được");
    expect(onRebuild).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("còn đoạn khác cùng chữ nguồn: cảnh báo chúng sẽ đổi theo; không có thì không cảnh báo", () => {
    const twin = { ...p, id: "p9-01-abcdef", page: 9 };
    const other = { ...p, id: "p3-01-ffffff", source_key: "k2" };
    const map = new ParagraphMap({
      version: 1,
      source_pdf: "a.pdf",
      run_started_at: "t",
      paragraphs: [p, twin, other, { ...twin, id: "p12-01-abcdef" }],
    });
    expect(sameSourceCount(map, p)).toBe(2);
    expect(sameSourceCount(map, other)).toBe(0);
    expect(sameSourceCount(null, p)).toBe(0);
    expect(sameSourceCount(map, { ...p, source_key: "" })).toBe(0);
    open({ sameSource: 2 });
    expect(screen.getByRole("note").textContent).toBe("Có 2 đoạn khác có chữ gốc giống hệt. Chúng cũng đổi theo.");
    cleanup();
    open({ sameSource: 0 });
    expect(screen.queryByRole("note")).toBeNull();
  });

  it("đoạn không có placeholder: không có danh sách giữ nguyên", () => {
    open({ paragraph: { ...p, src_raw: "Plain text", dst_raw: "Chữ thường" } });
    expect(screen.queryByLabelText("Placeholder và thẻ phải giữ")).toBeNull();
  });

  describe("ô sửa dạng chip: các tình huống biên", () => {
    const content = () => document.querySelector(".cm-content") as HTMLElement;
    const tokens = () => [...document.querySelectorAll(".cm-token")].map((c) => (c as HTMLElement).dataset.token);

    it("mở ra thì focus nằm trong ô sửa; bấm nhãn cũng đưa focus vào ô", () => {
      open();
      expect(content().contains(document.activeElement)).toBe(true);
      (document.activeElement as HTMLElement).blur();
      fireEvent.click(screen.getByText("Bản dịch"));
      expect(content().contains(document.activeElement)).toBe(true);
    });

    it("Backspace ngay sau chip xóa cả chip: báo thiếu, bấm nút chèn lại đúng chỗ con trỏ thì hết lỗi và có thể lưu", () => {
      const { save } = open();
      moveCursor(editorText().indexOf("{v1}") + 4);
      fireEvent.keyDown(content(), { key: "Backspace" });
      expect(editorText()).toBe("Giá trị  là 3,5 <style id='2'>đây</style>");
      expect(tokens()).toEqual(["<style id='2'>", "</style>"]);
      expect(screen.getByRole("alert").textContent).toContain("{v1}");
      expect(save.disabled).toBe(true);
      moveCursor(editorText().indexOf("  là") + 1);
      fireEvent.click(screen.getByRole("button", { name: "{v1} +" }));
      expect(editorText()).toBe(p.dst_raw);
      expect(screen.queryByRole("alert")).toBeNull();
      expect(tokens()).toEqual(["{v1}", "<style id='2'>", "</style>"]);
    });

    it("gõ thêm một thẻ lạ (kể cả `<i>`) thì báo có thêm, không cho lưu", () => {
      const { save } = open();
      typeInEditor("Giá trị {v1} là 3,5 <i><style id='2'>đây</style>");
      const alert = screen.getByRole("alert").textContent ?? "";
      expect(alert).toContain("có thêm <i>");
      expect(save.disabled).toBe(true);
    });

    it("chèn chữ có thẻ vào giữa câu: chip cập nhật và giá trị gửi đi là chuỗi thô", async () => {
      const { props } = open({ paragraph: { ...p, src_raw: "A {v1} B {v2} C", dst_raw: "A {v1} B C" } });
      expect(tokens()).toEqual(["{v1}"]);
      typeInEditor("A {v1} B {v2} C");
      expect(tokens()).toEqual(["{v1}", "{v2}"]);
      fireEvent.click(screen.getByRole("button", { name: "Lưu chỗ sửa" }));
      await waitFor(() => expect(props.onSave).toHaveBeenCalledWith("A {v1} B {v2} C"));
    });

    it("Esc và Cmd+Enter gõ trong ô nổi bọt lên hộp thoại: đóng, và lưu mà không thêm dòng trống", async () => {
      const { props } = open();
      typeInEditor("Giá trị {v1} bằng 3,5 <style id='2'>đây</style>");
      fireEvent.keyDown(content(), { key: "Enter", metaKey: true });
      await waitFor(() => expect(props.onSave).toHaveBeenCalledWith("Giá trị {v1} bằng 3,5 <style id='2'>đây</style>"));
      expect(editorText()).not.toContain("\n");
      fireEvent.keyDown(content(), { key: "Escape" });
      await waitFor(() => expect(props.onClose).toHaveBeenCalled());
    });

    it("đoạn có thẻ kéo qua nhiều dòng (`<` … `>`): mở được, sửa và lưu được", async () => {
      const raw = "x < 3\nvà y > 2 {v1}";
      const { props } = open({ paragraph: { ...p, src_raw: raw, dst_raw: raw } });
      expect(tokens()).toEqual(["< 3\nvà y >", "{v1}"]);
      expect(editorText()).toBe(raw);
      typeInEditor("X < 3\nvà y > 2 {v1}");
      fireEvent.click(screen.getByRole("button", { name: "Lưu chỗ sửa" }));
      await waitFor(() => expect(props.onSave).toHaveBeenCalledWith("X < 3\nvà y > 2 {v1}"));
    });

    it("gõ `<` giữa câu rồi `>` ở sau: chữ gõ tay hiện nguyên văn (không bị chip nuốt), báo thiếu và thừa thẻ để sửa được", () => {
      const raw = "A <b>x</b>";
      open({ paragraph: { ...p, src_raw: raw, dst_raw: raw } });
      typeInEditor("nếu a < b thì <b>x</b>");
      expect(tokens()).toEqual(["</b>"]);
      expect(content().textContent).toContain("nếu a < b thì <b>x");
      expect(screen.getByRole("alert").textContent).toContain("thiếu <b>");
    });

    it("bản dịch có xuống dòng kiểu Windows: mở ra vẫn là chưa đổi (nút Lưu khóa), gõ rồi trả về như cũ cũng là chưa đổi", () => {
      const raw = "Giá trị {v1} là 3,5\r\n<style id='2'>đây</style>";
      const { save } = open({ paragraph: { ...p, dst_raw: raw } });
      expect(save.disabled).toBe(true);
      typeInEditor("Giá trị {v1} là 3,5\n<style id='2'>đây!</style>");
      expect(save.disabled).toBe(false);
      typeInEditor("Giá trị {v1} là 3,5\n<style id='2'>đây</style>");
      expect(save.disabled).toBe(true);
    });

    it("đoạn chỉ có `<b>` và không có placeholder: danh sách giữ nguyên có đủ cặp thẻ, xóa một thẻ thì có nút chèn lại", () => {
      open({ paragraph: { ...p, src_raw: "<b>Chưa hiểu đủ:</b> có ngữ cảnh", dst_raw: "<b>Chưa hiểu đủ:</b> có ngữ cảnh" } });
      expect(screen.getByLabelText("Placeholder và thẻ phải giữ").querySelectorAll("code")).toHaveLength(2);
      typeInEditor("Chưa hiểu đủ:</b> có ngữ cảnh");
      expect(screen.getByRole("button", { name: "<b> +" })).toBeTruthy();
    });
  });

  it("giải thích lý do bằng lời người đọc", () => {
    expect(explainProblem(REASON_TOKENS, { missing: ["{v1}"], extra: ["{v2}"] })).toContain("đang thiếu {v1}; có thêm {v2}");
    expect(explainProblem(REASON_NUMBERS, { missing: [], extra: [] }, { missing: ["3.5", "10"], extra: [] })).toContain(
      "Thiếu các số 3.5, 10 có trong bản gốc",
    );
    expect(explainProblem(REASON_NUMBERS, { missing: [], extra: [] }, { missing: [], extra: ["7"] })).toContain(
      "Có thêm số 7 không có trong bản gốc",
    );
    expect(explainProblem("lý do lạ", { missing: [], extra: [] })).toBe("lý do lạ");
  });
});

describe("kiểm số ngay khi gõ, cùng luật chốt chặn của lõi", () => {
  const numbered: ParagraphRecord = {
    ...p,
    src_text: "Năm 2019 x có 3.5",
    src_raw: "Năm 2019 <style id='3'>x</style> có 3.5 {v1}",
    dst_raw: "Năm 2019 <style id='3'>x</style> có 3,5 {v1}",
  };

  it("thiếu số: nêu đúng số như bản gốc viết, không cho lưu", () => {
    const { save } = open({ paragraph: numbered });
    typeInEditor("Năm <style id='3'>x</style> có 3,5 {v1} nữa");
    expect(screen.getByRole("alert").textContent).toContain("Thiếu số 2019 có trong bản gốc");
    expect(save.disabled).toBe(true);
  });

  it("thừa số: nêu số thêm vào", () => {
    open({ paragraph: numbered });
    typeInEditor("Năm 2019 <style id='3'>x</style> có 3,5 {v1} và 42");
    expect(screen.getByRole("alert").textContent).toContain("Có thêm số 42 không có trong bản gốc");
  });

  it("số trong thẻ không tính là chữ số; đổi dấu thập phân thì được", () => {
    const { save } = open({ paragraph: numbered });
    typeInEditor("Vào năm 2019 <style id='3'>x</style> có 3.5 {v1}");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(save.disabled).toBe(false);
    expect(numberDiff(numbered.src_raw, "Năm 2019 <style id='9'>x</style> 3,5 {v1}")).toEqual({ missing: [], extra: [] });
  });

  it("bộ ca dùng chung với lõi: lý do khớp lõi, lý do về số luôn kèm số thiếu hoặc thừa", () => {
    for (const c of guardCases.cases) {
      if (c.source === null) continue;
      expect(editProblem(c.source, c.text), c.what).toBe(c.stripped);
      const d = numberDiff(c.source, c.text.trim());
      if (c.stripped === REASON_NUMBERS) expect(d.missing.length + d.extra.length, c.what).toBeGreaterThan(0);
      if (c.stripped === null) expect(d, c.what).toEqual({ missing: [], extra: [] });
    }
  });
});
