// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { RecentView } from "../translate/client";
import type { RunRecord, RunStats } from "../translate/sidecar";
import fixture from "./fixtures/runs.jsonl?raw";
import { StatsScreen } from "./stats-screen";

afterEach(cleanup);

const NOW = new Date(2026, 10, 24, 10, 0, 0);
const RUNS: RunRecord[] = fixture
  .split("\n")
  .filter((l) => l.trim())
  .map((l) => JSON.parse(l) as RunRecord);
const ODD_MODEL = RUNS.find((r) => r.run_id === "la-1")!.model!;

const recent = (over: Partial<RecentView>): RecentView => ({
  pdf: "/sach/bert.pdf",
  out_dir: "/sach/bert-vi",
  date: "2026-09-10",
  total_pages: 16,
  model: null,
  pages: null,
  status: "ok",
  opened_at: "2026-11-20T10:00:00+07:00",
  last_page: null,
  last_read_at: null,
  title: null,
  title_vi: null,
  pdf_exists: true,
  outputs_exist: true,
  ...over,
});

function setup(stats: RunStats | null = { runs: RUNS, skipped: 0 }, recents: RecentView[] = []) {
  const onOpen = vi.fn();
  const view = render(<StatsScreen stats={stats} recents={recents} onOpen={onOpen} now={NOW} />);
  return { ...view, onOpen };
}

// Metric tiles at the top of the screen, before the model comparison blocks with the same metric names
const tile = (label: string) => screen.getAllByText(label)[0].parentElement!;

describe("StatsScreen", () => {
  it("bốn ô số liệu của 6 tháng gần nhất, gồm cả lần bị hủy", () => {
    setup();
    expect(within(tile("Tổng chi phí")).getByText("0,81 USD")).toBeTruthy();
    expect(within(tile("Tổng chi phí")).getByText(/gồm 1 lần lỗi hoặc bị hủy/)).toBeTruthy();
    expect(within(tile("Số trang đã dịch")).getByText("62 trang")).toBeTruthy();
    expect(within(tile("Số trang đã dịch")).getByText("3 bài")).toBeTruthy();
    expect(within(tile("Chi phí mỗi trang")).getByText("0,013 USD")).toBeTruthy();
    expect(within(tile("Tháng tốn nhiều nhất")).getByText("Tháng 10")).toBeTruthy();
    expect(within(tile("Tháng tốn nhiều nhất")).getByText("0,35 USD")).toBeTruthy();
    expect(screen.getByText(/Tháng này 0,14 USD, cao hơn 6% so với trung bình 0,13 USD mỗi tháng của 5 tháng trước/)).toBeTruthy();
  });

  it("đổi khoảng thời gian thì đổi số", () => {
    setup();
    fireEvent.click(screen.getByRole("button", { name: "3 tháng" }));
    expect(within(tile("Tổng chi phí")).getByText("0,76 USD")).toBeTruthy();
    expect(within(tile("Số trang đã dịch")).getByText("58 trang")).toBeTruthy();
    expect(within(tile("Số trang đã dịch")).getByText("2 bài")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Tất cả" }));
    expect(within(tile("Tổng chi phí")).getByText("0,91 USD")).toBeTruthy();
    expect(within(tile("Số trang đã dịch")).getByText("67 trang")).toBeTruthy();
    expect(within(tile("Số trang đã dịch")).getByText("4 bài")).toBeTruthy();
  });

  it("bài đã dựng lại không làm mất tiền tháng trước; tháng không chạy là 0", () => {
    setup();
    fireEvent.click(screen.getByRole("button", { name: /Xem bảng số/ }));
    const row = (month: string) => screen.getByRole("cell", { name: month }).closest("tr")!;
    expect(within(row("Tháng 9/2026")).getByText("0,27 USD")).toBeTruthy();
    expect(within(row("Tháng 9/2026")).getByText("16")).toBeTruthy();
    expect(within(row("Tháng 11/2026")).getByText("0,14 USD")).toBeTruthy();
    expect(within(row("Tháng 11/2026")).getByText("20")).toBeTruthy();
    expect(within(row("Tháng 7/2026")).getByText("0,00 USD")).toBeTruthy();
    expect(screen.getAllByRole("row")).toHaveLength(1 + 6);
  });

  it("chi phí theo lượt cộng usage của từng lần chạy", () => {
    setup();
    const card = screen.getByText("Chi phí theo lượt").closest("[data-slot=card]") as HTMLElement;
    // glossary 0.04 + 0.05 + 0.02 + 0.01; draft 0.1 + 0.002 + 0.12 + 0.01 + 0.05 + 0.04; review 0.13 + 0.18 + 0.06
    expect(within(card).getByText("Rút thuật ngữ").nextElementSibling!.textContent).toBe("0,12 USD");
    expect(within(card).getByText("Dịch nháp").nextElementSibling!.textContent).toBe("0,32 USD");
    expect(within(card).getByText("Soát").nextElementSibling!.textContent).toBe("0,37 USD");
    expect(within(card).getByText(/Lượt soát chiếm 45,6% chi phí/)).toBeTruthy();
  });

  it("so sánh model: ba chỉ số, đánh dấu thấp nhất ở từng cột", () => {
    setup();
    const cost = screen.getByRole("region", { name: "Chi phí mỗi trang" });
    expect(within(cost).getAllByText("thấp nhất")).toHaveLength(1);
    // deepseek: (0.27 + 0.002 + 0.1) / 21 pages = 0.018; claude: 0.49 / 42 = 0.012; unknown model: 0.05 / 4 = 0.0125
    expect(within(cost).getByText("0,012 USD").parentElement!.textContent).toContain("thấp nhất");
    const time = screen.getByRole("region", { name: "Thời gian mỗi trang" });
    // claude: (264 + 240) seconds / 42 pages = 12 seconds; unknown model 60 / 4 = 15; deepseek (300 + 120) / 21 = 20
    expect(within(time).getByText("12 giây").parentElement!.textContent).toContain("thấp nhất");
    const fix = screen.getByRole("region", { name: "Đoạn phải sửa khi soát" });
    // claude 14 / 300; deepseek 50 / 350; unknown model has no review
    expect(within(fix).getByText("4,7%").parentElement!.textContent).toContain("thấp nhất");
    expect(within(fix).getByText("chưa có số")).toBeTruthy();
  });

  it("model có ký tự lạ trong tên không làm hỏng thẻ <style>", () => {
    const { container } = setup();
    const styles = [...container.querySelectorAll("style")].map((s) => s.innerHTML);
    for (const css of styles) {
      expect(css).not.toContain("</style");
      expect(css).not.toContain("display:none");
    }
    const models = styles.find((css) => css.includes("--color-m0"));
    expect(models).toMatch(/--color-m0: var\(--chart-1\);\s+--color-m1: var\(--chart-2\);\s+--color-m2: var\(--chart-3\);\s+}/);
    expect(screen.getAllByText(ODD_MODEL.split("/").pop()!)).toHaveLength(3);
  });

  it("chưa có lần chạy nào: Empty kèm Mở PDF", () => {
    const { onOpen } = setup({ runs: [], skipped: 0 });
    expect(screen.getByText("Chưa có lần dịch nào")).toBeTruthy();
    expect(screen.queryByRole("group", { name: "Khoảng thời gian" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Mở PDF" }));
    expect(onOpen).toHaveBeenCalledOnce();
  });

  it("dữ liệu ít hơn khoảng đã chọn thì ghi rõ mới có N tháng", () => {
    setup({ runs: RUNS.filter((r) => r.started_at.startsWith("2026-1")), skipped: 0 });
    expect(screen.getByText(/Mới có 2 tháng dữ liệu/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Xem bảng số/ }));
    expect(screen.getAllByRole("row")).toHaveLength(1 + 2);
  });

  it("bài đã dịch mà không có runs.jsonl được đếm là không đủ số liệu", () => {
    setup({ runs: RUNS, skipped: 1 }, [
      recent({}),
      recent({ pdf: "/sach/cu-hon.pdf", out_dir: "/sach/cu-hon-vi" }),
      recent({ pdf: "/sach/moi.pdf", out_dir: "/sach/moi-vi", status: "new" }),
    ]);
    expect(screen.getByText(/^2 bài không đủ số liệu/)).toBeTruthy();
  });

  it("đang đọc sổ: chưa hiện số", () => {
    setup(null);
    expect(screen.getByLabelText("Đang đọc sổ lần chạy")).toBeTruthy();
    expect(screen.queryByText("Tổng chi phí")).toBeNull();
  });
});
