import { EventType } from "@ag-ui/core";
import { describe, expect, it } from "vitest";
import { delta, fakeAssist, finished, runStarted, settle, stoppedEvent, textEnd, textStart } from "../test/fake-assist";
import { type AskTransport, type AssistEvent, ask, type RawAssistEvent } from "./assist";

/** Transport whose `assist_ask` only returns when the test calls `release()` (like Rust waiting for the core to start). */
function slowTransport() {
  const subs = new Set<(e: RawAssistEvent) => void>();
  const cancels: string[] = [];
  let release = () => {};
  const transport: AskTransport = {
    listen: async (fn) => {
      subs.add(fn);
      return () => void subs.delete(fn);
    },
    ask: () => new Promise<void>((r) => (release = r)),
    cancel: async (id) => {
      cancels.push(id);
      // Like Rust: a question waiting for startup is reported `RUN_ERROR` `cancelled` immediately.
      [...subs].forEach((fn) => fn({ id, event: stoppedEvent() }));
    },
  };
  return { transport, cancels, release: () => release() };
}

async function collect(handle: ReturnType<typeof ask>, seen: AssistEvent[]) {
  for await (const e of handle.events) seen.push(e);
}

describe("ask: dừng trong lúc trợ lý đang khởi động", () => {
  it("gửi lệnh dừng ngay, không chờ assist_ask trả về", async () => {
    const t = slowTransport();
    const handle = ask({ mode: "explain", model: "", outDir: "/x", selection: "a" }, t.transport);
    const seen: AssistEvent[] = [];
    const done = collect(handle, seen);
    await settle();
    handle.cancel();
    await settle();
    expect(t.cancels).toEqual([handle.id]);
    await done;
    expect(seen).toEqual([{ type: EventType.RUN_ERROR, message: "Đã dừng theo yêu cầu", code: "cancelled" }]);
    // assist_ask returns later: no second stop command is sent because the question has already ended.
    t.release();
    await settle();
    expect(t.cancels).toEqual([handle.id]);
  });
});

describe("ask: chỉ RUN_FINISHED và RUN_ERROR kết thúc câu hỏi", () => {
  it("RUN_STARTED, TEXT_MESSAGE_START/END và bước không kết thúc; sự kiện sau RUN_FINISHED bị bỏ", async () => {
    const a = fakeAssist();
    const handle = a.askFn({ mode: "chat", model: "", outDir: "/x", messages: [{ role: "user", content: "?" }] });
    const seen: AssistEvent[] = [];
    let ended = false;
    const done = collect(handle, seen).then(() => (ended = true));
    await settle();
    for (const e of [
      runStarted(),
      textStart(),
      { type: EventType.STEP_STARTED, stepName: "search_book" } as const,
      delta("đáp"),
      textEnd(),
    ])
      a.emit(e);
    await settle();
    expect(ended).toBe(false);
    expect(a.listeners()).toBe(1);
    a.emit(finished(null));
    a.emit(delta("muộn"));
    await done;
    expect(seen.map((e) => e.type)).toEqual([
      EventType.RUN_STARTED,
      EventType.TEXT_MESSAGE_START,
      EventType.STEP_STARTED,
      EventType.TEXT_MESSAGE_CONTENT,
      EventType.TEXT_MESSAGE_END,
      EventType.RUN_FINISHED,
    ]);
    expect(a.listeners()).toBe(0);
  });

  it("một sự kiện sai giao thức AG-UI kết thúc câu hỏi bằng RUN_ERROR, không treo", async () => {
    const a = fakeAssist();
    const handle = a.askFn({ mode: "explain", model: "", outDir: "/x", selection: "a" });
    const seen: AssistEvent[] = [];
    const done = collect(handle, seen);
    await settle();
    a.emit(delta("phần đầu"));
    a.emitRaw({ type: EventType.TEXT_MESSAGE_CONTENT, messageId: "m" }); // `delta` missing
    await done;
    expect(seen.map((e) => e.type)).toEqual([EventType.TEXT_MESSAGE_CONTENT, EventType.RUN_ERROR]);
    expect(seen[1]).toMatchObject({ code: "protocol" });
  });
});
