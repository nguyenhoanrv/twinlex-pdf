import { EventType } from "@ag-ui/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { delta, fakeAssist, finished, runError, runStarted, settle, stoppedEvent, textEnd, textStart } from "../test/fake-assist";
import { type AnswerAction, type AnswerState, answerReducer, initialAnswer, isActive, pump } from "./answer";

const run = (...actions: AnswerAction[]): AnswerState => actions.reduce(answerReducer, initialAnswer);
const usage = { prompt_tokens: 1, completion_tokens: 2, cost_usd: null };

describe("answerReducer", () => {
  it("waits, streams, then finishes", () => {
    expect(run().status).toBe("waiting");
    const s = run(delta("Xin "), delta("chào"));
    expect(s).toMatchObject({ status: "streaming", text: "Xin chào" });
    expect(answerReducer(s, finished(usage))).toMatchObject({ status: "done", usage });
  });

  it("run start and message start/end change nothing: still waiting, still streaming", () => {
    expect(run(runStarted(), textStart())).toEqual(initialAnswer);
    const s = run(runStarted(), textStart(), delta("a"), textEnd());
    expect(s).toMatchObject({ status: "streaming", text: "a" });
    expect(answerReducer(s, { type: EventType.STEP_STARTED, stepName: "search_book" })).toBe(s);
  });

  it("reads usage from RUN_FINISHED.result, null when missing or malformed", () => {
    expect(run(finished(null)).usage).toBeNull();
    expect(run({ type: EventType.RUN_FINISHED, threadId: "t", runId: "r" })).toMatchObject({ status: "done", usage: null });
    expect(run({ type: EventType.RUN_FINISHED, threadId: "t", runId: "r", result: { usage: { prompt_tokens: "1" } } }).usage).toBeNull();
  });

  it("ignores empty deltas (still waiting: keep the dots)", () => {
    expect(run(delta("")).status).toBe("waiting");
  });

  it("stops: keeps the partial text and ignores the late events", () => {
    const s = run(delta("một phần"), { type: "stop" });
    expect(s.status).toBe("stopping");
    const stopped = answerReducer(s, stoppedEvent());
    expect(stopped).toMatchObject({ status: "stopped", text: "một phần" });
    expect(answerReducer(stopped, delta("muộn"))).toBe(stopped);
    expect(answerReducer(stopped, runError("x"))).toBe(stopped);
  });

  it("RUN_ERROR cancelled is stopped (kept) even without a local Stop; interrupted is an error (not kept)", () => {
    expect(run(delta("phần đã nhận"), stoppedEvent())).toMatchObject({ status: "stopped", text: "phần đã nhận" });
    expect(run(delta("dở"), runError("Trợ lý dừng bất ngờ", "interrupted"))).toMatchObject({
      status: "error",
      error: "Trợ lý dừng bất ngờ",
    });
  });

  it("treats an error after Stop as stopped (the user meant to stop)", () => {
    expect(run({ type: "stop" }, runError("đã hủy", "interrupted")).status).toBe("stopped");
  });

  it("reports errors, including the assistant dying mid-answer", () => {
    expect(run(delta("a"), runError("tiến trình trợ lý đã thoát", "interrupted"))).toMatchObject({
      status: "error",
      error: "tiến trình trợ lý đã thoát",
      text: "a",
    });
    expect(run(runError("")).error).toBe("Trợ lý báo lỗi.");
    expect(run({ type: "fail", message: "Chưa chọn model" }).status).toBe("error");
  });

  it("ignores events after done", () => {
    const done = run(finished(usage));
    expect(answerReducer(done, stoppedEvent())).toBe(done);
    expect(isActive(done.status)).toBe(false);
  });
});

describe("pump", () => {
  afterEach(() => vi.useRealTimers());

  it("feeds events until the end and releases the listener", async () => {
    const a = fakeAssist();
    const h = a.askFn({ mode: "explain", model: "m", outDir: "/d", selection: "x" });
    const seen: AnswerAction[] = [];
    const done = pump(
      h,
      (e) => seen.push(e),
      () => true,
    );
    await settle();
    a.emit(delta("a"));
    a.emit(finished(usage));
    await done;
    expect(seen.map((e) => e.type)).toEqual([EventType.TEXT_MESSAGE_CONTENT, EventType.RUN_FINISHED]);
    expect(a.listeners()).toBe(0);
  });

  it("does not end at RUN_STARTED or TEXT_MESSAGE_START, only at RUN_FINISHED / RUN_ERROR", async () => {
    const a = fakeAssist();
    const h = a.askFn({ mode: "explain", model: "m", outDir: "/d", selection: "x" });
    const seen: AnswerAction[] = [];
    let ended = false;
    const done = pump(
      h,
      (e) => seen.push(e),
      () => true,
    ).then(() => (ended = true));
    await settle();
    a.emit(runStarted());
    a.emit(textStart());
    await settle();
    expect(ended).toBe(false);
    a.emit(delta("x"));
    a.emit(textEnd());
    await settle();
    expect(ended).toBe(false);
    a.emit(runError("lỗi nhà cung cấp", "llm"));
    await done;
    expect(seen.map((e) => e.type)).toEqual([
      EventType.RUN_STARTED,
      EventType.TEXT_MESSAGE_START,
      EventType.TEXT_MESSAGE_CONTENT,
      EventType.TEXT_MESSAGE_END,
      EventType.RUN_ERROR,
    ]);
    expect(a.listeners()).toBe(0);
  });

  it("every event, not only text, resets the silence timer", async () => {
    vi.useFakeTimers();
    const a = fakeAssist({ ackCancel: false });
    const h = a.askFn({ mode: "explain", model: "m", outDir: "/d", selection: "x" });
    const seen: AnswerAction[] = [];
    const done = pump(
      h,
      (e) => seen.push(e),
      () => true,
      1000,
    );
    await vi.advanceTimersByTimeAsync(10);
    for (const e of [runStarted(), textStart(), { type: EventType.STEP_STARTED, stepName: "search_book" } as const]) {
      await vi.advanceTimersByTimeAsync(800);
      a.emit(e);
    }
    await vi.advanceTimersByTimeAsync(800);
    expect(seen.some((e) => e.type === "fail")).toBe(false);
    a.emit(finished(usage));
    await done;
    expect(seen.map((e) => e.type)).toEqual([
      EventType.RUN_STARTED,
      EventType.TEXT_MESSAGE_START,
      EventType.STEP_STARTED,
      EventType.RUN_FINISHED,
    ]);
  });

  it("stops delivering once the owner is gone", async () => {
    const a = fakeAssist();
    const h = a.askFn({ mode: "explain", model: "m", outDir: "/d", selection: "x" });
    let alive = true;
    const seen: AnswerAction[] = [];
    const done = pump(
      h,
      (e) => seen.push(e),
      () => alive,
    );
    await settle();
    alive = false;
    a.emit(delta("late"));
    h.cancel();
    await done;
    await settle();
    expect(seen).toEqual([]);
    expect(a.listeners()).toBe(0);
  });

  it("turns a failed start into a local RUN_ERROR", async () => {
    const a = fakeAssist();
    a.failNextAsk("command assist_ask not found");
    const seen: AnswerAction[] = [];
    await pump(
      a.askFn({ mode: "explain", model: "m", outDir: "/d", selection: "x" }),
      (e) => seen.push(e),
      () => true,
    );
    expect(seen).toEqual([{ type: EventType.RUN_ERROR, message: "command assist_ask not found" }]);
  });

  it("gives up with an error when the assistant stays silent", async () => {
    const a = fakeAssist({ ackCancel: false });
    const h = a.askFn({ mode: "explain", model: "m", outDir: "/d", selection: "x" });
    const seen: AnswerAction[] = [];
    await pump(
      h,
      (e) => seen.push(e),
      () => true,
      20,
    );
    expect(seen[0]).toMatchObject({ type: "fail" });
    await settle();
    expect(a.cancels).toEqual([a.requests[0].id]);
  });
});
