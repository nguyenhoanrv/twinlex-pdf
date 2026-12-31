// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { QueueJob } from "../state/queue";
import { type AppState, initialState } from "../state/store";
import type { TranslateResult } from "../translate/client";
import { TranslatedPaneState, type TranslatedPaneView, translatedPaneViewOf } from "./translated-pane-state";

afterEach(cleanup);

const job = (patch: Partial<QueueJob> = {}): QueueJob => ({
  id: "j1",
  pdf: "/d/a.pdf",
  outDir: "/d/a-vi",
  kind: "translate",
  pages: null,
  options: { model: null, noReview: false, ignoreCache: false },
  estimate: null,
  numPages: null,
  phase: "running",
  stage: "translate",
  percent: 40,
  message: "",
  startedAt: Date.now(),
  stageStartedAt: { glossary: 1, translate: 2 },
  costUsd: null,
  stderr: [],
  outcome: null,
  result: null,
  error: null,
  ...patch,
});

const doc = (jobs: QueueJob[], patch: Partial<AppState> = {}): AppState => ({
  ...initialState,
  doc: { path: "/d/a.pdf" },
  queue: { jobs },
  ...patch,
});

describe("translatedPaneViewOf", () => {
  it("đủ bốn trạng thái khi chưa có bản dịch", () => {
    expect(translatedPaneViewOf(doc([]))).toEqual({ kind: "none" });
    const running = job();
    expect(translatedPaneViewOf(doc([running]))).toEqual({ kind: "running", job: running });
    const other = job({ id: "j0", pdf: "/d/b.pdf" });
    const waiting = job({ id: "j2", phase: "waiting", stage: null });
    expect(translatedPaneViewOf(doc([other, job({ id: "j3", pdf: "/d/c.pdf", phase: "waiting" }), waiting]))).toEqual({
      kind: "waiting",
      job: waiting,
      position: 2,
    });
    const failed = job({ phase: "error", error: { message: "429", logPath: null, tail: [] } });
    expect(translatedPaneViewOf(doc([failed]))).toEqual({ kind: "error", job: failed });
  });

  it("đã có bản dịch thì null; lần lỗi cũ đã được thử lại xong hay bị hủy thì là chưa dịch", () => {
    const translation = { mono: "/d/a-vi/a.mono.pdf", date: "x", result: {} as TranslateResult };
    expect(translatedPaneViewOf(doc([job()], { translation }))).toBeNull();
    expect(translatedPaneViewOf(doc([job({ phase: "error" }), job({ id: "j2", phase: "cancelled" })]))).toEqual({ kind: "none" });
    expect(translatedPaneViewOf({ ...initialState })).toBeNull();
  });
});

function show(view: TranslatedPaneView) {
  const handlers = { onTranslate: vi.fn(), onRetry: vi.fn(), onOpenSettings: vi.fn(), onShowLog: vi.fn() };
  render(<TranslatedPaneState view={view} settingsModel="openrouter/b" {...handlers} />);
  return handlers;
}

describe("TranslatedPaneState", () => {
  it("chưa dịch: thẻ Chưa có bản dịch, nút Dịch… mở hộp thoại", () => {
    const h = show({ kind: "none" });
    expect(screen.getByText("Chưa có bản dịch")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Dịch…/ }));
    expect(h.onTranslate).toHaveBeenCalledTimes(1);
  });

  it("đang dịch: ba bước rút gọn, bước bỏ qua và phần trăm của bước đang chạy", () => {
    show({ kind: "running", job: job() });
    expect(screen.getByText("Đang dịch tài liệu này")).toBeTruthy();
    const steps = screen.getAllByRole("listitem");
    expect(steps.map((s) => s.dataset.state)).toEqual(["skip", "done", "active"]);
    expect(steps[2].textContent).toContain("40%");
    expect(screen.queryByRole("button", { name: /Dịch…/ })).toBeNull();
  });

  it("đang chờ: Thứ N trong hàng đợi", () => {
    show({ kind: "waiting", job: job({ phase: "waiting" }), position: 3 });
    expect(screen.getByText("Thứ 3 trong hàng đợi")).toBeTruthy();
  });

  it("lỗi: nguyên nhân dễ hiểu, Thử lại đúng job, Mở Cài đặt, Xem nhật ký khi có nhật ký", () => {
    const failed = job({
      phase: "error",
      error: { message: "429 Too Many Requests", logPath: "/d/a-vi/run.log", tail: ["dòng cuối"] },
    });
    const h = show({ kind: "error", job: failed });
    expect(screen.getByRole("alert").textContent).toContain("Nhà cung cấp đang giới hạn số lần gọi");
    fireEvent.click(screen.getByRole("button", { name: /Thử lại/ }));
    expect(h.onRetry).toHaveBeenCalledWith("j1");
    fireEvent.click(screen.getByRole("button", { name: "Mở Cài đặt" }));
    expect(h.onOpenSettings).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Xem nhật ký" }));
    expect(h.onShowLog).toHaveBeenCalledWith(failed);
  });

  it("gói hết lượt: Dịch tiếp, hoặc dịch tiếp bằng model vừa chọn trong Cài đặt", () => {
    const failed = job({
      phase: "error",
      options: { model: "claude/a", noReview: true, ignoreCache: false },
      error: { message: "hết lượt", logPath: null, tail: [], code: "plan_limit" },
    });
    const h = show({ kind: "error", job: failed });
    expect(screen.getByRole("alert").textContent).toContain("Gói Claude đã hết lượt");
    fireEvent.click(screen.getByRole("button", { name: "Dịch tiếp" }));
    expect(h.onRetry).toHaveBeenLastCalledWith("j1");
    fireEvent.click(screen.getByRole("button", { name: "Dịch tiếp bằng openrouter/b" }));
    expect(h.onRetry).toHaveBeenLastCalledWith("j1", "openrouter/b");
    fireEvent.click(screen.getByRole("button", { name: "Đổi model…" }));
    expect(h.onOpenSettings).toHaveBeenCalled();
  });
});

it("đang tải phần cần cho lần dịch đầu: hiện lời kèm phần trăm, cả ba bước chưa tới", () => {
  show({ kind: "running", job: job({ stage: "prepare", message: "Đang tải model", percent: 42.4, stageStartedAt: { prepare: 1 } }) });
  expect(screen.getByText("Đang tải model · 42%")).toBeTruthy();
  expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBeNull();
  expect(screen.getAllByText("chưa tới")).toHaveLength(3);
});
