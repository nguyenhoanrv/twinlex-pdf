// For tests: a fake assistant that goes through the real `ask()` with a fake `AskTransport`, so tests also cover how the app reads events.
// Events are AG-UI events in the `{id, event}` envelope, like the lines Rust forwards from the core.
import { EventType } from "@ag-ui/core";
import { type AskHandle, type AskRequest, type AssistEvent, ask, type RawAssistEvent, type Usage } from "../translate/assist";

/** AG-UI events of a question, as the core writes them. */
export const runStarted = (): AssistEvent => ({ type: EventType.RUN_STARTED, threadId: "t", runId: "r" });
/** `messageId`: the core uses `<request id>.answer`, one per question; tests with a single question can keep the default. */
export const textStart = (messageId = "m"): AssistEvent => ({ type: EventType.TEXT_MESSAGE_START, messageId, role: "assistant" });
export const delta = (text: string, messageId = "m"): AssistEvent => ({ type: EventType.TEXT_MESSAGE_CONTENT, messageId, delta: text });
export const textEnd = (messageId = "m"): AssistEvent => ({ type: EventType.TEXT_MESSAGE_END, messageId });
export const finished = (usage: Usage | null): AssistEvent => ({
  type: EventType.RUN_FINISHED,
  threadId: "t",
  runId: "r",
  result: { usage },
});
export const runError = (message: string, code?: string): AssistEvent => ({
  type: EventType.RUN_ERROR,
  message,
  ...(code ? { code } : {}),
});
/** What the core (or Rust, for a question still waiting for startup) sends after Stop. */
export const stoppedEvent = (): AssistEvent => runError("Đã dừng theo yêu cầu", "cancelled");

/** Events of a whole-book question, as the core writes them (assist.py): the `search_book` call of request `rid`, index progress, steps. */
export const searchStart = (rid: string): AssistEvent => ({
  type: EventType.TOOL_CALL_START,
  toolCallId: `${rid}.search`,
  toolCallName: "search_book",
  parentMessageId: `${rid}.answer`,
});
export const searchArgs = (rid: string, query: string): AssistEvent => ({
  type: EventType.TOOL_CALL_ARGS,
  toolCallId: `${rid}.search`,
  delta: JSON.stringify({ query, keywords: [] }),
});
export const searchEnd = (rid: string): AssistEvent => ({ type: EventType.TOOL_CALL_END, toolCallId: `${rid}.search` });
export const searchResult = (rid: string, result: unknown): AssistEvent => ({
  type: EventType.TOOL_CALL_RESULT,
  messageId: `${rid}.search-result`,
  toolCallId: `${rid}.search`,
  content: JSON.stringify(result),
  role: "tool",
});
export const stepStarted = (stepName: string): AssistEvent => ({ type: EventType.STEP_STARTED, stepName });
export const stepFinished = (stepName: string): AssistEvent => ({ type: EventType.STEP_FINISHED, stepName });
export const indexProgress = (rid: string, stage: string, done: number, total: number): AssistEvent => ({
  type: EventType.ACTIVITY_SNAPSHOT,
  messageId: `${rid}.index`,
  activityType: "book_index",
  content: { stage, done, total },
  replace: true,
});

export interface FakeAssist {
  askFn: (request: AskRequest) => AskHandle;
  requests: { id: string; request: AskRequest }[];
  cancels: string[];
  /** Sends an event for request number `index` (default: the newest request). */
  emit(event: AssistEvent, index?: number): void;
  /** Sends a raw envelope line for request number `index` (default: the newest), e.g. a broken event. */
  emitRaw(event: unknown, index?: number): void;
  /** Number of `assist://event` listeners still open (to check for leaks). */
  listeners(): number;
  /** Makes `assist_ask` fail (e.g. Rust does not have the command yet). */
  failNextAsk(message: string): void;
}

export function fakeAssist(opts: { ackCancel?: boolean } = {}): FakeAssist {
  const ackCancel = opts.ackCancel ?? true;
  const subs = new Set<(e: RawAssistEvent) => void>();
  const requests: FakeAssist["requests"] = [];
  const cancels: string[] = [];
  let fail: string | null = null;
  const send = (e: RawAssistEvent) => [...subs].forEach((fn) => fn(e));
  const transport = {
    listen: async (fn: (e: RawAssistEvent) => void) => {
      subs.add(fn);
      return () => void subs.delete(fn);
    },
    ask: async (id: string, request: AskRequest) => {
      if (fail) {
        const m = fail;
        fail = null;
        throw new Error(m);
      }
      requests.push({ id, request });
    },
    cancel: async (id: string) => {
      cancels.push(id);
      if (ackCancel) queueMicrotask(() => send({ id, event: stoppedEvent() }));
    },
  };
  const idOf = (index?: number) => {
    const r = requests[index ?? requests.length - 1];
    if (!r) throw new Error("chưa có request nào");
    return r.id;
  };
  return {
    askFn: (request) => ask(request, transport),
    requests,
    cancels,
    emit(event, index) {
      send({ id: idOf(index), event });
    },
    emitRaw(event, index) {
      send({ id: idOf(index), event } as RawAssistEvent);
    },
    listeners: () => subs.size,
    failNextAsk(message) {
      fail = message;
    },
  };
}

/** Waits for pending promises and microtasks to finish. */
export const settle = async (rounds = 5) => {
  for (let i = 0; i < rounds; i++) await new Promise((r) => setTimeout(r, 0));
};
