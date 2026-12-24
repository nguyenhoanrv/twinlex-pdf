// Contract between the UI and the assistant `twinlex assist --stdio` (through the Rust `assist_*` commands).
// The webview never sends raw strings to the core's stdin: Rust receives a typed request, checks its size, then builds the JSON line itself.
// The contract for the stdin and stdout lines lives in packages/contracts/schema/ (assist-request, assist-event); the envelope types here are
// generated from it (@twinlex/contracts). The events of a question are AG-UI events, typed and checked with `@ag-ui/core`.
// `AskRequest` below is the request the webview sends to Rust, not a stdin line.
import { type AGUIEvent, EventType } from "@ag-ui/core";
import { EventSchemas } from "@ag-ui/core/schemas";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type * as assistEvent from "@twinlex/contracts/assist-event";
import type * as assistRequest from "@twinlex/contracts/assist-request";
import type * as notes from "@twinlex/contracts/notes";

export type AssistMode = assistRequest.AskRequest["mode"];
/** `passage` (default): the open passage; `book` (chat only): the whole book, searched by the core. */
export type AskScope = NonNullable<assistRequest.AskRequest["scope"]>;
export type Side = notes.Side;

export type ChatMessage = assistRequest.ChatMessage;

export interface AskRequest {
  mode: AssistMode;
  /** Model from Settings; sent with every request so changing the model takes effect immediately. */
  model: string;
  /** Translation folder (already known through probe or recents); Rust rejects unknown folders. */
  outDir: string;
  /** Selection (required for Explain; optional for chat). */
  selection?: string;
  paragraphId?: string;
  side?: Side;
  /** Chat: history, the last message is the user's. Explain: left empty. */
  messages?: ChatMessage[];
  /** What the answer draws on. There is no path field: for `book`, Rust fills in the original PDF of `outDir` itself. */
  scope?: AskScope;
}

/** Tokens and cost of one answer: `result.usage` of `RUN_FINISHED`. */
export interface Usage {
  prompt_tokens: number;
  completion_tokens: number;
  /** Null when the price is unknown. */
  cost_usd: number | null;
}

/** Raw `assist://event` payload (one stdout line of the core, or a line Rust writes): `ready`, a session `error` without `id`, or
 *  `{id, event}` carrying one AG-UI event of the question `id`. */
export type RawAssistEvent = assistEvent.AssistEvent;

/** One AG-UI event of a question (the envelope's `id` removed). */
export type AssistEvent = AGUIEvent;

/** `RUN_ERROR.code` when the user pressed Stop: what has arrived is kept. `interrupted` (process stopped) and other codes keep nothing. */
export const STOPPED_CODE = "cancelled";

/** Only `RUN_FINISHED` and `RUN_ERROR` end a question; every other event (run start, text, steps, tool calls, activity) does not. */
export const isFinal = (e: AssistEvent): boolean => e.type === EventType.RUN_FINISHED || e.type === EventType.RUN_ERROR;

/** A `RUN_ERROR` made in the UI (the request could not be sent, or a line broke the protocol). */
export const localRunError = (message: string, code?: string): AssistEvent => ({
  type: EventType.RUN_ERROR,
  message,
  ...(code ? { code } : {}),
});

/** The `usage` of a `RUN_FINISHED` result, or null when it is missing or not in the expected shape. */
export function usageOf(result: unknown): Usage | null {
  const usage = (result as { usage?: unknown } | null | undefined)?.usage as Partial<Usage> | null | undefined;
  if (!usage || typeof usage !== "object") return null;
  const { prompt_tokens: p, completion_tokens: c, cost_usd: cost } = usage;
  if (typeof p !== "number" || typeof c !== "number" || !(cost === null || typeof cost === "number")) return null;
  return { prompt_tokens: p, completion_tokens: c, cost_usd: cost };
}

/** Checks the AG-UI event of an envelope with `@ag-ui/core`. A broken event still ends the question (as a protocol error), so the UI
 *  never waits for an answer that cannot come. */
function readEvent(raw: unknown): AssistEvent {
  const parsed = EventSchemas.safeParse(raw);
  if (parsed.success) return parsed.data as AssistEvent;
  return localRunError(
    "Trợ lý gửi một sự kiện không đúng giao thức AG-UI. Hãy thử lại; nếu vẫn vậy, kiểm tra lõi trong Cài đặt.",
    "protocol",
  );
}

/** State of the assistant process, channel `assist://state`. */
export interface AssistState {
  status: "starting" | "ready" | "restarting" | "failed" | "stopped";
  message?: string;
}

export interface AssistConfig {
  envFile: string | null;
  corePath: string | null;
}

/** Sets the env file and the core for the assistant. Changing the env file makes Rust restart the process; changing the model does not. */
export const assistConfigure = (config: AssistConfig) => invoke<void>("assist_configure", { config });
export const assistAsk = (id: string, request: AskRequest) => invoke<void>("assist_ask", { id, request });
export const assistCancel = (id: string) => invoke<void>("assist_cancel", { id });

export const onAssistState = (fn: (s: AssistState) => void): Promise<UnlistenFn> =>
  listen<AssistState>("assist://state", (e) => fn(e.payload));
export const onAssistEvent = (fn: (e: RawAssistEvent) => void): Promise<UnlistenFn> =>
  listen<RawAssistEvent>("assist://event", (e) => fn(e.payload));

let counter = 0;
export const newRequestId = (): string => `q${Date.now().toString(36)}-${(counter++).toString(36)}`;

export interface AskHandle {
  id: string;
  events: AsyncIterable<AssistEvent>;
  cancel(): void;
}

/**
 * Sends a question and returns its AG-UI events as an AsyncIterable (ends after `RUN_FINISHED` or `RUN_ERROR`).
 * `cancel()` sends a stop command; the iterable still ends with `RUN_ERROR` `cancelled` once the core confirms. Calling `cancel()` several
 * times is fine.
 */
export function ask(request: AskRequest, transport: AskTransport = defaultTransport): AskHandle {
  const id = newRequestId();
  const queue: AssistEvent[] = [];
  let wake: (() => void) | null = null;
  let finished = false;
  let unlisten: UnlistenFn | null = null;

  const push = (e: AssistEvent) => {
    if (finished) return; // nothing after the final event (an invalid late line, a duplicate end)
    queue.push(e);
    if (isFinal(e)) finished = true;
    wake?.();
  };
  let askSettled = false;
  const listening = transport
    .listen((raw) => {
      if ("id" in raw && raw.id === id) push(readEvent(raw.event));
    })
    .then((un) => {
      unlisten = un;
    });
  const ready = listening.then(async () => {
    try {
      await transport.ask(id, request);
    } catch (e) {
      push(localRunError(e instanceof Error ? e.message : String(e)));
    } finally {
      askSettled = true;
    }
  });

  async function* iterate(): AsyncGenerator<AssistEvent> {
    try {
      // Only wait until events are being listened to, not for `assist_ask`: the `cancelled` of a question waiting for startup arrives before it returns.
      await listening;
      for (;;) {
        while (queue.length) {
          const e = queue.shift()!;
          yield e;
          if (isFinal(e)) return;
        }
        if (finished) return;
        await new Promise<void>((r) => (wake = r));
        wake = null;
      }
    } finally {
      unlisten?.();
      unlisten = null;
    }
  }

  return {
    id,
    events: iterate(),
    cancel: () => {
      const send = () => (finished ? undefined : transport.cancel(id).catch(() => undefined));
      // `assist_ask` only returns once the core is ready (the first time can be slow): send the stop command now, Rust can stop a question
      // waiting for startup. Send it again after `assist_ask` returns, in case the stop command reaches Rust before the question.
      if (!askSettled) void listening.then(send);
      void ready.then(send);
    },
  };
}

/** For tests: replaces the real `invoke` and `listen` with fakes. */
export interface AskTransport {
  listen(fn: (e: RawAssistEvent) => void): Promise<UnlistenFn>;
  ask(id: string, request: AskRequest): Promise<void>;
  cancel(id: string): Promise<void>;
}

const defaultTransport: AskTransport = { listen: onAssistEvent, ask: assistAsk, cancel: assistCancel };
