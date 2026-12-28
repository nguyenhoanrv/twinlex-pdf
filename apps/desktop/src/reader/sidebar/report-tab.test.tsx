// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ParagraphMap } from "../../pdf/parmap";
import { emptyQueue, type QueueAction, queueReducer } from "../../state/queue";
import { settle } from "../../test/fake-assist";
import type { TranslateResult } from "../../translate/client";
import type { ParagraphRecord, ReviewEntry, RunRecord } from "../../translate/sidecar";
import resultFixture from "./fixtures/result.json";
import runsFixture from "./fixtures/runs.jsonl?raw";
import { reportOf } from "./report-data";
import { checkItems, ReportTab, useReview } from "./report-tab";
import { fakeReader, withState } from "./test-utils";

afterEach(cleanup);

const result = resultFixture as unknown as TranslateResult;
const runs = runsFixture
  .split("\n")
  .filter(Boolean)
  .map((l) => JSON.parse(l) as RunRecord);

const para = (id: string, page: number, key: string): ParagraphRecord => ({
  id,
  page,
  kind: "body",
  src_box: [0, 0, 1, 1],
  dst_boxes: [[0, 0, 1, 1]],
  src_text: "s",
  dst_text: "d",
  source_key: key,
  src_raw: "s",
  dst_raw: "d",
});
const map = new ParagraphMap({
  version: 1,
  source_pdf: "/sach/bai.pdf",
  run_started_at: "t",
  paragraphs: [para("p2-01", 2, "k1"), para("p5-03", 5, "k2"), para("p7-01", 7, "k2")],
});
const rejected = new Map([["p2-01", "số khác chữ nguồn"]]);
const review: ReviewEntry[] = [
  { run_id: "r1", status: "rejected", source_key: "k2", reason: "bản soát đổi số" },
  { run_id: "r1", status: "changed", source_key: "k1", draft: "a", final: "b" },
  { run_id: "r1", status: "rejected", source_key: "mất", reason: "x" },
];
const translation = { mono: "/sach/bai-vi/bai.vi.mono.pdf", result, date: result.finished_at };

describe("số liệu của tab Bản dịch", () => {
  it("cộng mọi lần chạy của tài liệu (cả lần bị hủy); đoạn đã soát và đã sửa chỉ của các lần còn góp vào bản dịch", () => {
    const r = reportOf(result, runs, review);
    expect(r.passes.map((p) => [p.pass, Number(p.usd.toFixed(3))])).toEqual([
      ["glossary", 0.05],
      ["draft", 0.122],
      ["review", 0.131],
    ]);
    expect(r.shareOf).toBe("usd");
    expect(r.passes.reduce((n, p) => n + p.share, 0)).toBeCloseTo(1);
    expect(r.totalUsd).toBeCloseTo(0.303);
    expect(r.runs.map((x) => [x.kind, x.status])).toEqual([
      ["rebuild", "ok"],
      ["translate", "ok"],
      ["translate", "cancelled"],
    ]);
    expect(r.seconds).toBe(380);
    expect(r.reviewed).toBe(122);
    expect(r.changed).toBe(19);
    expect(r.reviewRejected).toBe(2);
    expect(r.models).toEqual(["deepseek-chat"]);
  });

  it("không có sổ lần chạy: lấy lần dịch đầu và lần gần nhất trong result.json", () => {
    const r = reportOf(result, null, []);
    expect(r.passes.map((p) => Number(p.usd.toFixed(3)))).toEqual([0.04, 0.102, 0.131]);
    expect(r.totalUsd).toBeCloseTo(0.273);
    expect(r.seconds).toBe(320);
    expect(r.reviewed).toBe(2);
    expect(r.changed).toBe(1);
  });

  it("lần chạy dùng gói: không có tiền nhưng cũng không phải chưa rõ giá, tỉ lệ các lượt tính theo token", () => {
    const usage = Object.fromEntries(
      Object.entries(result.usage!).map(([k, u]) => [k, { ...u, cost_usd: null, billing: "plan" as const }]),
    );
    const plan = { ...result, first_run: undefined, usage, cost_usd: null, billing: "plan" as const, model: "claude/x" };
    const r = reportOf(plan, null, []);
    expect(r).toMatchObject({ totalUsd: null, unpricedRuns: 0, planRuns: 1, shareOf: "tokens", tokens: 24000 });
    expect(r.passes.map((p) => p.share)).toEqual([0, 0.5, 0.5]);
  });

  it("cần kiểm tra chỉ gồm chỗ sửa tay bị từ chối và chỗ lượt soát bị chốt chặn từ chối, mỗi mục đúng trang", () => {
    const items = checkItems(map, rejected, review);
    expect(items.map((i) => [i.kind, i.paragraphId, i.page])).toEqual([
      ["override", "p2-01", 2],
      ["review", "p5-03", 5],
      ["review", null, null],
    ]);
    expect(items[0].detail).toBe("số khác chữ nguồn");
    expect(items[1].detail).toContain("bản soát đổi số");
  });
});

describe("ReportTab", () => {
  const show = (over: Parameters<typeof withState>[1] = {}, props: Partial<Parameters<typeof ReportTab>[0]> = {}) => {
    const reader = fakeReader();
    const on = { onTranslate: vi.fn(), onRetry: vi.fn(), onOpenReview: vi.fn() };
    render(
      withState(<ReportTab reader={reader} map={map} rejected={rejected} review={review} {...on} {...props} />, {
        doc: { path: "/sach/bai.pdf" },
        translation,
        runStats: { runs, skipped: 0 },
        ...over,
      }),
    );
    return { reader, ...on };
  };

  it("hiện danh sách cần kiểm tra, bấm tới đúng đoạn; lượt soát; chi phí theo lượt và tổng; từng lần chạy", async () => {
    const { reader, onOpenReview } = show();
    const list = screen.getByRole("list", { name: "Các mục cần kiểm tra" });
    const buttons = within(list).getAllByRole("button");
    expect(buttons).toHaveLength(3);
    expect(buttons[0].textContent).toContain("Tr. 2");
    expect(buttons[1].textContent).toContain("Tr. 5");
    fireEvent.click(buttons[1]);
    expect(reader.overlay.revealParagraph).toHaveBeenCalledWith("p5-03");
    expect((buttons[2] as HTMLButtonElement).disabled).toBe(true);
    const card = (name: string) => screen.getByRole("region", { name }).textContent ?? "";
    expect(card("Lượt soát đã sửa")).toContain("15,6%");
    expect(card("Lượt soát đã sửa")).toContain("19 trên 122 đoạn đã soát");
    fireEvent.click(screen.getByRole("button", { name: "Xem các chỗ sửa" }));
    expect(onOpenReview).toHaveBeenCalled();
    expect(card("Chi phí")).toContain("0,303 USD");
    expect(card("Chi phí")).toContain("3 lần chạy");
    expect(card("Chi phí")).toContain("6 phút 20 giây");
    expect(card("Chi phí")).toMatch(/Ước tính/);
    expect(card("Các lượt dịch")).toContain("Rút thuật ngữ0,050 USD");
    expect(card("Các lượt dịch")).toContain("Dịch nháp0,122 USD");
    expect(card("Các lượt dịch")).toContain("Soát0,131 USD");
    expect(card("Nguồn đoạn dịch")).toContain("AI dịch mới1");
    fireEvent.click(screen.getByRole("button", { name: "Từng bước và từng lần chạy" }));
    await act(() => settle());
    const rows = within(screen.getByRole("list", { name: "Các lần chạy" })).getAllByRole("listitem");
    expect(rows.map((r) => r.textContent)).toEqual([
      expect.stringContaining("Dựng lại trang 3-5"),
      expect.stringContaining("Dịch trang 1-12"),
      expect.stringContaining("đã hủy"),
    ]);
  });

  it("dịch bằng gói, lượt soát tắt: nêu tên gói, không nói chưa rõ giá, không có thẻ lượt soát", () => {
    const usage = Object.fromEntries(
      Object.entries(result.usage!).map(([k, u]) => [
        k,
        k === "review" ? { ...u, calls: 0, cost_usd: 0 } : { ...u, cost_usd: null, billing: "plan" as const },
      ]),
    );
    const plan: TranslateResult = {
      ...result,
      first_run: undefined,
      usage,
      cost_usd: null,
      billing: "plan",
      model: "claude/x",
      review_model: null,
    };
    show({ translation: { ...translation, result: plan }, runStats: null });
    const cost = screen.getByRole("region", { name: "Chi phí" }).textContent ?? "";
    expect(cost).toContain("Gói Claude");
    expect(cost).not.toMatch(/chưa rõ giá|USD/i);
    expect(screen.getByRole("region", { name: "Các lượt dịch" }).textContent).toContain("Soátđã tắt");
    expect(screen.queryByRole("region", { name: "Lượt soát đã sửa" })).toBeNull();
  });

  it("không có gì cần kiểm tra thì báo rõ", () => {
    show({}, { rejected: new Map(), review: [] });
    expect(screen.getByText("Không có gì cần kiểm tra.")).toBeTruthy();
  });

  it("chưa dịch, đang chờ, đang dịch, lỗi: câu giải thích và nút phù hợp", () => {
    const act1 = show({ translation: null });
    expect(screen.getByText(/Dịch tài liệu để xem/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Dịch…" }));
    expect(act1.onTranslate).toHaveBeenCalled();
    cleanup();
    const options = { model: null, noReview: false, ignoreCache: false };
    const queued = (actions: QueueAction[]) => actions.reduce(queueReducer, emptyQueue);
    const add: QueueAction = { type: "add", id: "j", pdf: "/sach/bai.pdf", outDir: "/sach/bai-vi", options };
    show({ translation: null, queue: queued([add]) });
    expect(screen.getByText(/đang chờ dịch/)).toBeTruthy();
    cleanup();
    show({ translation: null, queue: queued([add, { type: "starting", id: "j" }]) });
    expect(screen.getByText(/đang được dịch/)).toBeTruthy();
    cleanup();
    const stopped = queued([add, { type: "starting", id: "j" }, { type: "exit", id: "j", code: null, cancelled: true }]);
    expect(stopped.jobs[0].phase).toBe("cancelled");
    const act2 = show({ translation: null, queue: stopped });
    expect(screen.getByText(/bị dừng giữa chừng/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Thử lại" }));
    expect(act2.onRetry).toHaveBeenCalledWith("j");
  });
});

describe("useReview", () => {
  it("đọc review.jsonl của bản dịch đang mở; lỗi thì coi như rỗng", async () => {
    const load = vi.fn(async () => review);
    let got: ReviewEntry[] = [];
    function Probe({ r }: { r: TranslateResult | null }) {
      got = useReview(r, load);
      return null;
    }
    render(<Probe r={result} />);
    await act(() => settle());
    expect(load).toHaveBeenCalledWith("/sach/bai-vi");
    expect(got).toHaveLength(3);
    cleanup();
    const failing = vi.fn(async () => {
      throw new Error("hỏng");
    });
    function Probe2() {
      got = useReview(result, failing);
      return null;
    }
    render(<Probe2 />);
    await act(() => settle());
    expect(got).toEqual([]);
  });
});
