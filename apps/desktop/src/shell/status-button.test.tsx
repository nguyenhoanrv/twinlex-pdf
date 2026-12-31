// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ParagraphMap } from "../pdf/parmap";
import type { QueueJob } from "../state/queue";
import { type AppState, noParmap } from "../state/store";
import type { TranslateResult } from "../translate/client";
import type { ParagraphRecord } from "../translate/sidecar";
import { linkOffReason, StatusButton, type StatusInput, type StatusView, statusOf } from "./status-button";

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
  percent: 42.4,
  message: "",
  startedAt: Date.now() - 65_000,
  stageStartedAt: {},
  costUsd: 0.012,
  stderr: [],
  outcome: null,
  result: null,
  error: null,
  ...patch,
});

const para = (id: string, page: number): ParagraphRecord => ({
  id,
  page,
  kind: "body",
  src_box: [0, 0, 1, 1],
  dst_boxes: [],
  src_text: "a",
  dst_text: "b",
  source_key: id,
  src_raw: "a",
  dst_raw: "b",
});
const map = new ParagraphMap({
  version: 1,
  source_pdf: "/d/a.pdf",
  run_started_at: "2026-11-24T10:00:00+07:00",
  paragraphs: [para("p9", 9), para("p2", 2)],
});

const none: StatusInput = { job: null, waiting: null, rejected: new Map(), map: null, pending: 0, mapLoading: false };
const rejected = new Map([
  ["p9", "thiếu số 3"],
  ["p2", "thiếu số 7"],
]);

describe("thứ tự ưu tiên của nút trạng thái", () => {
  it("đang chạy > đã xếp hàng > bị từ chối > dựng lại", () => {
    const running = job();
    const waiting = job({ id: "j2", kind: "rebuild", phase: "waiting" });
    const all: StatusInput = { job: running, waiting, rejected, map, pending: 3, mapLoading: false };
    expect(statusOf(all)).toEqual({ kind: "busy", job: running });
    expect(statusOf({ ...all, job: null })).toEqual({ kind: "queued", job: waiting });
    expect(statusOf({ ...all, job: null, waiting: null })).toEqual({ kind: "rejected", count: 2, firstId: "p2" });
    expect(statusOf({ ...all, job: null, waiting: null, rejected: new Map() })).toEqual({ kind: "rebuild", count: 3 });
    expect(statusOf(none)).toBeNull();
  });

  it("bản đồ đoạn mới đang nạp thì chưa hiện Dựng lại", () => {
    expect(statusOf({ ...none, pending: 2, mapLoading: true })).toBeNull();
  });
});

describe("bốn dạng của nút trạng thái", () => {
  const show = (view: StatusView) => {
    const handlers = { onStop: vi.fn(), onUnqueue: vi.fn(), onShowRejected: vi.fn(), onRebuild: vi.fn(), onShowLog: vi.fn() };
    render(<StatusButton view={view} {...handlers} />);
    return handlers;
  };

  it("đang dịch: phần trăm, bấm để xem chi tiết và Dừng", async () => {
    const h = show({ kind: "busy", job: job() });
    const trigger = screen.getByRole("button", { name: /Đang dịch: Dịch.*42%/ });
    expect(trigger.textContent).toContain("42%");
    fireEvent.click(trigger);
    fireEvent.click(await screen.findByRole("button", { name: "Dừng" }));
    expect(h.onStop).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Xem nhật ký" }));
    expect(h.onShowLog).toHaveBeenCalled();
    expect(screen.getByText("≈ 0,012 USD")).toBeTruthy();
  });

  it("đang tải phần cần cho lần dịch đầu: phần trăm nằm trong lời, thanh không đầy lên rồi về 0", () => {
    show({ kind: "busy", job: job({ stage: "prepare", message: "Đang tải model", percent: 42.4 }) });
    const trigger = screen.getByRole("button", { name: /Đang tải model · 42%/ });
    expect(trigger.textContent).not.toContain("%");
  });

  it("đang dừng: nút Dừng bị khóa", async () => {
    show({ kind: "busy", job: job({ kind: "rebuild", phase: "cancelling" }) });
    fireEvent.click(screen.getByRole("button", { name: /Đang dựng lại/ }));
    expect((await screen.findByRole("button", { name: "Đang dừng…" })).hasAttribute("disabled")).toBe(true);
  });

  it("dựng lại đã xếp hàng: bỏ khỏi hàng đợi", async () => {
    const h = show({ kind: "queued", job: job({ id: "j7", kind: "rebuild", phase: "waiting" }) });
    fireEvent.click(screen.getByRole("button", { name: /Dựng lại đã xếp hàng/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Bỏ khỏi hàng đợi" }));
    expect(h.onUnqueue).toHaveBeenCalledWith("j7");
  });

  it("chỗ sửa bị từ chối: nhảy tới đoạn đầu", () => {
    const h = show({ kind: "rejected", count: 2, firstId: "p2" });
    fireEvent.click(screen.getByRole("button", { name: /2 chỗ sửa bị từ chối/ }));
    expect(h.onShowRejected).toHaveBeenCalledWith("p2");
  });

  it("Dựng lại · N gọi dựng lại", () => {
    const h = show({ kind: "rebuild", count: 3 });
    fireEvent.click(screen.getByRole("button", { name: /Dựng lại · 3/ }));
    expect(h.onRebuild).toHaveBeenCalled();
  });
});

describe("làm sáng chéo đang tắt", () => {
  const translation = (result: Partial<TranslateResult> = {}): AppState["translation"] => ({
    mono: "/d/a-vi/a.vi.mono.pdf",
    date: "2026-11-24T10:00:00+07:00",
    result: {
      out_dir: "/d/a-vi",
      outputs: [],
      finished_at: "2026-11-24T10:00:00+07:00",
      run_id: "r1",
      run_ids: ["r1"],
      title: null,
      title_vi: null,
      ...result,
    } as TranslateResult,
  });

  it("lý do lấy từ paragraph_map_error của lõi, hay file hỏng; có bản đồ hay đang nạp thì không báo", () => {
    expect(
      linkOffReason({ translation: translation({ paragraph_map_error: "IL đã đổi" }), parmap: { ...noParmap, status: "missing" } }),
    ).toBe("Lõi không dựng được bản đồ đoạn: IL đã đổi");
    expect(linkOffReason({ translation: translation(), parmap: { ...noParmap, status: "missing" } })).toContain("không có bản đồ đoạn");
    expect(linkOffReason({ translation: translation(), parmap: { ...noParmap, status: "error", error: "JSON hỏng" } })).toContain(
      "JSON hỏng",
    );
    expect(linkOffReason({ translation: translation(), parmap: { ...noParmap, status: "ready" } })).toBeNull();
    expect(linkOffReason({ translation: translation(), parmap: { ...noParmap, status: "loading" } })).toBeNull();
    expect(linkOffReason({ translation: null, parmap: noParmap })).toBeNull();
  });

  it("đứng sau mọi dạng khác; bấm thì thấy lý do", async () => {
    expect(statusOf({ ...none, pending: 1, linkOff: "x" })).toEqual({ kind: "rebuild", count: 1 });
    expect(statusOf({ ...none, linkOff: "Lõi không dựng được bản đồ đoạn: IL đã đổi" })).toEqual({
      kind: "nolink",
      reason: "Lõi không dựng được bản đồ đoạn: IL đã đổi",
    });
    render(
      <StatusButton
        view={{ kind: "nolink", reason: "Lõi không dựng được bản đồ đoạn: IL đã đổi" }}
        onStop={vi.fn()}
        onUnqueue={vi.fn()}
        onShowRejected={vi.fn()}
        onRebuild={vi.fn()}
        onShowLog={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: /Làm sáng chéo đang tắt/ }));
    expect(await screen.findByText("Lõi không dựng được bản đồ đoạn: IL đã đổi")).toBeTruthy();
  });
});
