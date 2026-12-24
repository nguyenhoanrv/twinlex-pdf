// The AG-UI agent behind the Ask AI tab: a thin Observable over the existing `ask()` (which listens before it asks, sends Stop safely
// more than once and reports a request that could not start) and `pump()` (the 90-second silence clock, reset by every event).
// It never calls `invoke`/`listen` itself. The assistant-ui runtime of one document drives it.
import {
  AbstractAgent,
  type BaseEvent,
  EventType,
  type Message,
  type RunAgentInput,
  type RunFinishedEvent,
  type RunStartedEvent,
  type StepFinishedEvent,
  type TextMessageEndEvent,
  type ToolCallEndEvent,
} from "@ag-ui/client";
import { Observable } from "rxjs";
import { z } from "zod";
import { pump, SILENCE_TIMEOUT_MS } from "../../state/answer";
import { bookSearchOf, chatMeta, citationsOf, type LlmEntry, llmMessages, MAX_SELECTION, SEARCH_TOOL } from "../../state/chat";
import {
  type AskHandle,
  type AskRequest,
  type AskScope,
  type AssistEvent,
  isFinal,
  localRunError,
  ask as realAsk,
  STOPPED_CODE,
} from "../../translate/assist";

export type AskFn = (request: AskRequest) => AskHandle;

/** What the chat tab sends with each question (`runConfig.custom` of the appended message, which assistant-ui forwards as `forwardedProps.runConfig`). */
export interface ChatRunConfig {
  /** Model from Settings; empty lets the core use the model of its env file. */
  model: string;
  /** Quote card attached to the input box when the question was sent. */
  selection?: string;
  paragraphId?: string;
  side?: "src" | "dst";
  /** "Đoạn này" (default) or "Cả sách". */
  scope?: AskScope;
}

const runConfigSchema = z.object({
  model: z.string().catch(""),
  selection: z.string().min(1).optional().catch(undefined),
  paragraphId: z.string().min(1).optional().catch(undefined),
  side: z.enum(["src", "dst"]).optional().catch(undefined),
  scope: z.enum(["passage", "book"] as const satisfies readonly AskScope[]).catch("passage"),
});

/** Text of an AG-UI message (`content` is a string, or parts for a user message); non-text parts are not sent. */
function textOf(message: Message): string {
  const content = (message as { content?: unknown }).content;
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .filter(
      (p): p is { type: "text"; text: string } =>
        !!p && typeof p === "object" && (p as { type?: unknown }).type === "text" && typeof (p as { text?: unknown }).text === "string",
    )
    .map((p) => p.text)
    .join("\n\n");
}

/**
 * The chat history Rust accepts (`ChatMessage` is closed: role `user`/`assistant` and `content` only). Tool calls, tool results and every other
 * role are dropped, so a book excerpt returned by a tool never comes back outside the core's fence; an earlier answer's `[n]` becomes `[tr.N]`.
 * Answers in `failed` (their run ended in an error, not by Stop) stay on screen but are not sent back: only finished or stopped answers count;
 * the question before such an answer is still sent. The citation table of a whole-book answer comes from its search result (a tool
 * message, read here and never sent) or, for an answer loaded from chat.json, from its stored metadata.
 */
export function historyFor(messages: readonly Message[], failed: ReadonlySet<string> = new Set()) {
  const toolResults = new Map<string, unknown>();
  for (const m of messages) if (m.role === "tool") toolResults.set(m.toolCallId, m.content);
  const entries: LlmEntry[] = [];
  for (const m of messages) {
    if (m.role !== "user" && m.role !== "assistant") continue;
    if (m.role === "assistant" && failed.has(m.id)) continue;
    const meta = chatMeta((m as { metadata?: unknown }).metadata);
    let citations = meta.citations;
    if (m.role === "assistant") {
      const call = m.toolCalls?.find((c) => c.function.name === SEARCH_TOOL);
      const search = call ? bookSearchOf(toolResults.get(call.id)) : null;
      if (search) citations = citationsOf(search);
    }
    entries.push({
      role: m.role,
      content: textOf(m),
      ...(m.role === "user" && meta.quote ? { quote: meta.quote } : {}),
      ...(m.role === "assistant" && citations?.length ? { citations } : {}),
    });
  }
  return llmMessages(entries);
}

/** The `AskRequest` of one run: history from the run's messages, context and model from the forwarded run config. */
export function askRequestOf(outDir: string, input: RunAgentInput, failed?: ReadonlySet<string>): AskRequest {
  const forwarded = (input.forwardedProps as { runConfig?: unknown } | undefined)?.runConfig;
  const config = runConfigSchema.parse(forwarded && typeof forwarded === "object" ? forwarded : {});
  return {
    mode: "chat",
    model: config.model.trim(),
    outDir,
    messages: historyFor(input.messages, failed),
    ...(config.selection ? { selection: config.selection.slice(0, MAX_SELECTION) } : {}),
    ...(config.paragraphId ? { paragraphId: config.paragraphId } : {}),
    ...(config.side ? { side: config.side } : {}),
    scope: config.scope,
  };
}

const textMessageId = (e: AssistEvent): string | null =>
  e.type === EventType.TEXT_MESSAGE_START || e.type === EventType.TEXT_MESSAGE_CONTENT || e.type === EventType.TEXT_MESSAGE_END
    ? e.messageId
    : null;

export class TauriAgent extends AbstractAgent {
  private active: { cancel(): void; fail(message: string): void } | null = null;
  /** Ids of the answers whose run ended in an error (interrupted, timeout, assistant gone): never sent back as history. */
  private readonly failed = new Set<string>();

  constructor(
    readonly outDir: string,
    private readonly askFn: AskFn = realAsk,
    private readonly silenceMs = SILENCE_TIMEOUT_MS,
  ) {
    super();
  }

  run(input: RunAgentInput): Observable<BaseEvent> {
    return new Observable<BaseEvent>((subscriber) => {
      const handle = this.askFn(askRequestOf(this.outDir, input, this.failed));
      let closed = false;
      let cancelled = false;
      /** One stop command per question, whether it comes from Stop, a closed document or a failure. */
      const cancel = () => {
        if (cancelled) return;
        cancelled = true;
        handle.cancel();
      };
      /** Whether the core's RUN_STARTED came through (AG-UI only accepts RUN_STARTED or RUN_ERROR first). */
      let started = false;
      /** The text message the core opened and has not ended yet (AG-UI refuses RUN_FINISHED while one is open). */
      let openText: string | null = null;
      /** Steps and tool calls (whole-book search) the core opened and has not closed yet: closed here before a stopped run finishes. */
      const openSteps = new Set<string>();
      const openTools = new Set<string>();
      /** Text messages of this run: they are marked failed when the run ends in an error. */
      const texts = new Set<string>();
      const end = (event: BaseEvent) => {
        if (closed) return;
        closed = true;
        if (this.active === run) this.active = null;
        if (event.type === EventType.RUN_ERROR) for (const id of texts) this.failed.add(id);
        subscriber.next(event);
        subscriber.complete();
      };
      const run = {
        cancel,
        fail: (message: string) => {
          cancel();
          end(localRunError(message));
        },
      };
      this.active = run;
      void pump(
        handle,
        (action) => {
          if (closed || action.type === "stop") return;
          if (action.type === "fail") return end(localRunError(action.message, "timeout"));
          if (action.type === EventType.RUN_ERROR && action.code === STOPPED_CODE) {
            // Stopped by the user: AG-UI's own form of a cancelled run, so the answer keeps what had arrived.
            if (!started) {
              const start: RunStartedEvent = { type: EventType.RUN_STARTED, threadId: input.threadId, runId: input.runId };
              subscriber.next(start);
            }
            if (openText) {
              const close: TextMessageEndEvent = { type: EventType.TEXT_MESSAGE_END, messageId: openText };
              subscriber.next(close);
            }
            for (const toolCallId of openTools) {
              const close: ToolCallEndEvent = { type: EventType.TOOL_CALL_END, toolCallId };
              subscriber.next(close);
            }
            for (const stepName of openSteps) {
              const close: StepFinishedEvent = { type: EventType.STEP_FINISHED, stepName };
              subscriber.next(close);
            }
            const cancelled: RunFinishedEvent = {
              type: EventType.RUN_FINISHED,
              threadId: input.threadId,
              runId: input.runId,
              outcome: { type: "cancelled" },
            };
            return end(cancelled);
          }
          if (isFinal(action)) return end(action);
          if (action.type === EventType.RUN_STARTED) started = true;
          const id = textMessageId(action);
          if (id) texts.add(id);
          if (action.type === EventType.TEXT_MESSAGE_START) openText = id;
          else if (action.type === EventType.TEXT_MESSAGE_END && id === openText) openText = null;
          else if (action.type === EventType.STEP_STARTED) openSteps.add(action.stepName);
          else if (action.type === EventType.STEP_FINISHED) openSteps.delete(action.stepName);
          else if (action.type === EventType.TOOL_CALL_START) openTools.add(action.toolCallId);
          else if (action.type === EventType.TOOL_CALL_END) openTools.delete(action.toolCallId);
          subscriber.next(action);
        },
        () => !closed,
        this.silenceMs,
      );
      // Unsubscribed before the end (Stop, the document closed): tell the core to stop.
      return () => {
        if (closed) return;
        closed = true;
        if (this.active === run) this.active = null;
        cancel();
      };
    });
  }

  /** Stop pressed (assistant-ui aborts the run): send the stop command; what has arrived stays on screen. */
  override abortRun(): void {
    this.active?.cancel();
  }

  /** The assistant process is gone for good: end the running answer with an error instead of waiting for events that cannot come. */
  fail(message: string): void {
    this.active?.fail(message);
  }
}
