// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import pendingCases from "../../../../packages/contracts/fixtures/pending-changes-cases.json";
import { ParagraphMap } from "../pdf/parmap";
import { type OverrideEntry, OverridesStore, overridesFile, pendingChanges, UserGlossaryStore } from "../state/edits";
import { ROUGH_NOTE } from "../translate/estimate";
import type { ParagraphRecord, RebuildBaseline, UserTerm } from "../translate/sidecar";
import { cancelChanges, type RebuildItem, readable, rebuildItems, summarize } from "./rebuild-plan";
import { describePending, RebuildPreviewDialog, summaryText } from "./rebuild-preview-dialog";

afterEach(cleanup);

const paragraphs: ParagraphRecord[] = pendingCases.records.map((r) => ({
  ...r,
  kind: "body",
  src_box: [0, 0, 1, 1],
  dst_boxes: [],
  src_text: r.src_raw,
  dst_text: r.dst_raw,
}));
const map = new ParagraphMap({ version: 1, source_pdf: "x.pdf", run_started_at: "t", paragraphs });
const caseOf = (name: string) => pendingCases.cases.find((c) => c.name.startsWith(name))!;
const toOverrides = (o: Record<string, { source_key: string; translation: string } | undefined>): OverrideEntry[] =>
  Object.entries(o).flatMap(([id, x]) => (x ? [{ id, source_key: x.source_key, src_text: "", translation: x.translation }] : []));
const terms = (rows: string[][]): UserTerm[] => rows.map(([source, target]) => ({ source, target }));

// One edited paragraph (K1, on pages 1 and 3), a page-4 paragraph whose edit was just dropped (the PDF still has the edited text) and one new term ("masked", on page 2).
const edited = toOverrides(caseOf("sửa một đoạn").overrides).filter((o) => o.source_key === "K1");
const user = terms(caseOf("thêm thuật ngữ").user_terms);
const baseline: RebuildBaseline = { applied: [], memory: pendingCases.memory };
const input = { history: [], model: null, review: true };

function setup(overrides: OverrideEntry[] = edited, userTerms: UserTerm[] = user, base = baseline) {
  const pending = pendingChanges(map, overrides, userTerms, base);
  return { pending, items: rebuildItems(map, pending, overrides, userTerms, base, []) };
}

function renderDialog(items: RebuildItem[], overrides: OverrideEntry[] = edited, locked: string | null = null) {
  const onConfirm = vi.fn();
  render(
    <RebuildPreviewDialog
      open
      items={items}
      map={map}
      summarize={(s) => summarize(map, s, overrides, input)}
      locked={locked}
      onConfirm={onConfirm}
      onClose={vi.fn()}
    />,
  );
  const confirm = () => screen.getByRole("button", { name: /^Dựng lại \d+ mục$|^Hủy mọi chỗ sửa$/ }) as HTMLButtonElement;
  return { onConfirm, confirm };
}

describe("Xem lại trước khi dựng lại", () => {
  it("liệt kê đoạn sửa, đoạn về bản máy dịch và thuật ngữ, mỗi mục cũ → mới", () => {
    const { items } = setup();
    expect(items.map((i) => i.key)).toEqual(["o:o1", "r:p4-01-d", "t:masked"]);
    renderDialog(items);
    expect(screen.getByText("Trang 1 · đoạn 1")).toBeTruthy();
    expect(screen.getByText("[VI] alpha beta").className).toContain("line-through");
    expect(screen.getByText(edited[0].translation)).toBeTruthy();
    expect(screen.getByText("Về bản máy dịch")).toBeTruthy();
    expect(screen.getByText("[SUA] epsilon").className).toContain("line-through");
    expect(screen.getByText("[VI] epsilon")).toBeTruthy();
    expect(screen.getByText(/thêm mới “bị che”/)).toBeTruthy();
    expect(screen.getByText(/1 đoạn sửa tay, 1 đoạn về bản máy dịch, 1 thuật ngữ/)).toBeTruthy();
  });

  it("nút chân đổi nhãn theo lựa chọn; chân ghi số đoạn sẽ dịch lại và ước tính phần gọi LLM", () => {
    const { items } = setup();
    const { onConfirm, confirm } = renderDialog(items);
    expect(confirm().textContent).toBe("Dựng lại 3 mục");
    // K1 on pages 1 and 3, page 4 reverts to machine translation, "masked" on page 2 calls the LLM again
    const status = screen.getByRole("status").textContent ?? "";
    expect(status).toContain("4 đoạn sẽ dịch lại (3 đoạn áp chỗ sửa tay, 1 đoạn chứa thuật ngữ đã đổi gọi lại LLM)");
    expect(status).toContain(ROUGH_NOTE);
    fireEvent.click(screen.getByRole("checkbox", { name: "Giữ thuật ngữ masked" }));
    expect(confirm().textContent).toBe("Dựng lại 2 mục");
    expect(screen.getByRole("status").textContent).toContain("không gọi LLM nên không tốn phí");
    fireEvent.click(screen.getByRole("checkbox", { name: "Giữ chỗ sửa ở Trang 1 · đoạn 1" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Giữ chỗ sửa ở Trang 4 · đoạn 1" }));
    expect(confirm().textContent).toBe("Hủy mọi chỗ sửa");
    expect(screen.getByRole("status").textContent).toBe("Không còn mục nào được chọn.");
    fireEvent.click(screen.getByRole("checkbox", { name: "Giữ chỗ sửa ở Trang 4 · đoạn 1" }));
    fireEvent.click(confirm());
    expect(onConfirm).toHaveBeenCalledWith([items[1]], [items[0], items[2]]);
  });

  it("đang dựng lại: nêu lý do và khóa nút", () => {
    const { confirm } = renderDialog(setup().items, edited, "Lõi đang dịch hoặc dựng lại tài liệu này; chờ xong rồi sửa.");
    expect(confirm().disabled).toBe(true);
    expect(screen.getByRole("status").textContent).toContain("Lõi đang dịch");
  });

  it("mô tả gọn", () => {
    expect(describePending({ edited: [], restored: [], terms: ["a", "b", "c"] })).toBe("3 thuật ngữ");
    expect(summaryText({ paragraphs: 0, applied: 0, llm: 0, estimate: null })).toContain("Không đoạn nào phải dịch lại");
  });

  it("chữ thô hiện dễ đọc: bỏ thẻ kiểu chữ, công thức như chip", () => {
    expect(readable("Giá trị {v1} là <style id='2'>3,5</style>")).toBe("Giá trị ƒ1 là 3,5");
  });

  it("thuật ngữ: đổi bản đã áp, quay về bản lượt 0, xóa thuật ngữ đã thêm", () => {
    const base = [{ source: "masked", target: "che" }];
    const view = (cur: UserTerm[], applied: UserTerm[]) => {
      const b = { applied, memory: pendingCases.memory };
      return rebuildItems(map, pendingChanges(map, [], cur, b), [], cur, b, base).find((i) => i.kind === "term");
    };
    expect(view(terms([["masked", "bị che mới"]]), terms([["masked", "bị che"]]))).toMatchObject({
      change: "changed",
      before: "bị che",
      after: "bị che mới",
    });
    expect(view([], terms([["masked", "bị che"]]))).toMatchObject({ change: "reverted", before: "bị che", after: "che" });
    const b = { applied: terms([["gamma", "gam"]]), memory: pendingCases.memory };
    expect(rebuildItems(map, pendingChanges(map, [], [], b), [], [], b, []).find((i) => i.kind === "term")).toMatchObject({
      change: "removed",
      before: "gam",
      after: null,
    });
  });
});

describe("bỏ chọn rồi bấm: hủy đúng chỗ sửa, Hoàn tác đặt lại", () => {
  async function stores(overrides: OverrideEntry[], userTerms: UserTerm[]) {
    const o = new OverridesStore("/d/x-vi", () => undefined, {
      load: async () => overridesFile(overrides),
      save: vi.fn(async () => undefined),
    });
    const g = new UserGlossaryStore("/d/x-vi", () => undefined, { load: async () => userTerms, save: vi.fn(async () => undefined) });
    await Promise.all([o.load(), g.load()]);
    return { overrides: o, glossary: g };
  }

  it("đoạn sửa thì bỏ bản sửa, đoạn về bản máy dịch thì đặt lại chữ sửa trong PDF, thuật ngữ về bản lần trước", async () => {
    const s = await stores(edited, user);
    const { items } = setup();
    const undo = cancelChanges(items, s, baseline, [])!;
    expect(s.overrides.items.map((o) => [o.id, o.translation])).toEqual([["p4-01-d", "[SUA] epsilon"]]);
    expect(s.glossary.items).toEqual([]);
    // nothing left waiting for a rebuild
    expect(pendingChanges(map, s.overrides.items, s.glossary.items, baseline).total).toBe(0);
    expect(undo()).toBe(true);
    expect(s.overrides.items.map((o) => o.id)).toEqual(["o1"]);
    expect(s.glossary.items).toEqual(user);
    expect(pendingChanges(map, s.overrides.items, s.glossary.items, baseline).total).toBe(3);
  });

  it("PDF đang mang bản sửa cũ hơn: hủy bản sửa mới thì giữ bản cũ đó", async () => {
    const newer: OverrideEntry = { id: "p4-01-d", source_key: "K4", src_text: "epsilon", translation: "[SUA mới] epsilon" };
    const s = await stores([newer], []);
    const { items } = setup([newer], []);
    expect(items.map((i) => i.key)).toEqual(["o:p4-01-d"]);
    const undo = cancelChanges(items, s, baseline, [])!;
    expect(s.overrides.items.map((o) => o.translation)).toEqual(["[SUA] epsilon"]);
    expect(undo()).toBe(true);
    expect(s.overrides.items).toEqual([newer]);
  });

  it("chỉ hủy mục bị bỏ chọn", async () => {
    const s = await stores(edited, user);
    const { items } = setup();
    cancelChanges([items[2]], s, baseline, []);
    expect(s.overrides.items.map((o) => o.id)).toEqual(["o1"]);
    expect(s.glossary.items).toEqual([]);
  });
});
