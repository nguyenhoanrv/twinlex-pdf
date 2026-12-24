// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ParagraphMap } from "../pdf/parmap";
import type { ParagraphRecord, ReviewEntry } from "../translate/sidecar";
import { ReviewChangesDialog, reviewRows } from "./review-changes-dialog";

afterEach(cleanup);

const para = (id: string, page: number, key: string): ParagraphRecord => ({
  id,
  page,
  kind: "body",
  src_box: [0, 0, 1, 1],
  dst_boxes: [],
  src_text: key,
  dst_text: key,
  source_key: key,
  src_raw: key,
  dst_raw: key,
});
const map = new ParagraphMap({
  version: 1,
  source_pdf: "x.pdf",
  run_started_at: "t",
  paragraphs: [para("p1-01", 1, "a"), para("p2-01", 2, "b"), para("p2-02", 2, "c"), para("p5-01", 5, "c")],
});
const entries: ReviewEntry[] = [
  { run_id: "r1", status: "changed", source_key: "c", draft: "Nháp {v1} c", final: "Soát {v1} c" },
  { run_id: "r1", status: "changed", source_key: "a", draft: "Nháp a", final: "Soát a" },
  { run_id: "r1", status: "rejected", source_key: "b", draft: "Nháp b", edited: "Sửa b", reason: "số khác chữ nguồn" },
  {
    run_id: "r2",
    status: "changed",
    source_key: "ref",
    draft: "Tài liệu dịch",
    final: "[1] Devlin et al.",
    reason: "reference kept verbatim",
  },
];

describe("reviewRows: nối load_review với bản đồ đoạn", () => {
  it("chỉ dòng changed, nối qua source_key vào đoạn đầu tiên, xếp theo trang; không nối được thì cuối, không rõ trang", () => {
    const rows = reviewRows(map, entries);
    expect(rows.map((r) => [r.paragraphId, r.page, r.label])).toEqual([
      ["p1-01", 1, "Trang 1 · đoạn 1"],
      ["p2-02", 2, "Trang 2 · đoạn 2"],
      [null, null, null],
    ]);
    expect(rows[2].reason).toBe("giữ nguyên văn tài liệu tham khảo");
    expect(rows[0].reason).toBeNull();
    expect(reviewRows(null, entries).every((r) => r.page === null)).toBe(true);
  });
});

describe("Các chỗ lượt soát đã sửa", () => {
  const show = () => {
    const on = { onGo: vi.fn(), onClose: vi.fn() };
    render(<ReviewChangesDialog open map={map} entries={entries} loading={false} {...on} />);
    return on;
  };

  it("bản nháp gạch ngang, bản sau khi soát, lý do khi có; ghi chú về bộ nhớ đệm", () => {
    show();
    expect(screen.getByText(/3 đoạn trên 4/).textContent).toContain(
      "Đoạn lấy từ bộ nhớ đệm không qua lượt soát lần này nên không có trong danh sách.",
    );
    expect(screen.getByText("Nháp ƒ1 c").className).toContain("line-through");
    expect(screen.getByText("Soát ƒ1 c")).toBeTruthy();
    expect(screen.getByText("Lý do: giữ nguyên văn tài liệu tham khảo")).toBeTruthy();
    expect(screen.getAllByText("Không rõ trang").length).toBeGreaterThan(0);
  });

  it("lọc theo trang; Tới đoạn gọi đúng đoạn; dòng không nối được không có Tới đoạn", () => {
    const { onGo } = show();
    const filter = screen.getByRole("group", { name: "Lọc theo trang" });
    expect(
      within(filter)
        .getAllByRole("button")
        .map((b) => b.textContent),
    ).toEqual(["Tất cả · 3", "Trang 1 · 1", "Trang 2 · 1", "Không rõ trang · 1"]);
    expect(screen.getAllByRole("button", { name: "Tới đoạn" })).toHaveLength(2);
    fireEvent.click(within(filter).getByRole("button", { name: "Trang 2 · 1" }));
    expect(screen.queryByText("Soát a")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Tới đoạn" }));
    expect(onGo).toHaveBeenCalledWith("p2-02");
    fireEvent.click(within(filter).getByRole("button", { name: "Không rõ trang · 1" }));
    expect(screen.getByText("[1] Devlin et al.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Tới đoạn" })).toBeNull();
  });

  it("chưa có chỗ nào: báo rõ", () => {
    render(<ReviewChangesDialog open map={map} entries={[]} loading={false} onGo={vi.fn()} onClose={vi.fn()} />);
    expect(screen.getByText("Lượt soát chưa sửa đoạn nào của bản dịch này.")).toBeTruthy();
  });
});
