// The assistant-ui runtime of one document's chat. Mounted once per open translation, outside the sidebar (`key={outDir}` at the call site),
// so an answer keeps streaming while the tab is hidden and a document change unmounts the whole runtime: nothing can be written into
// another document. The runtime is the only owner of the messages on screen; `ChatStore` only stores them.
import type { AssistantRuntime } from "@assistant-ui/react";
import { useAgUiRuntime } from "@assistant-ui/react-ag-ui";
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { type ChatContext, type ChatMessageMeta, type ChatStore, chatHistory, EXPLAIN_QUESTION, MAX_SELECTION } from "../../state/chat";
import type { AskScope } from "../../translate/assist";
import { type AskFn, type ChatRunConfig, TauriAgent } from "./tauri-agent";

/** What the rest of the app can do with the chat of the open document. */
export interface ChatThread {
  readonly outDir: string;
  readonly runtime: AssistantRuntime;
  readonly store: ChatStore;
  /** Sends a question with the quote card attached to the input box, about the open passage or the whole book. */
  send(question: string, context: ChatContext | null, model: string, scope?: AskScope): void;
  /** First turn from the Explain card ("Hỏi tiếp"): the explain question with the selection, and the explanation as the answer, without an LLM call. */
  seedFromExplain(context: ChatContext, explanation: string): boolean;
  /** Clears the history (confirmation already asked); a running answer is cancelled and not saved. */
  clear(): void;
}

const userMeta = (context: ChatContext | null): ChatMessageMeta =>
  context ? { quote: context.quote.slice(0, MAX_SELECTION), ...(context.paragraphId ? { paragraph_id: context.paragraphId } : {}) } : {};

interface Props {
  store: ChatStore;
  /** Set when the assistant process died for good: a running answer ends with this error. */
  assistDown: string | null;
  onThread(thread: ChatThread | null): void;
  /** For tests: replaces the real `ask()`. */
  askFn?: AskFn;
}

export function ChatRuntimeHost({ store, assistDown, onThread, askFn }: Props) {
  const [agent] = useState(() => new TauriAgent(store.outDir, askFn));
  const [history] = useState(() => chatHistory(store));
  const snap = useSyncExternalStore(store.subscribe, store.getSnapshot);
  // Locked while chat.json is loading, and for good when it is broken (nothing is written over it).
  const runtime = useAgUiRuntime({ agent, adapters: { history }, isDisabled: snap.status !== "ready" });

  useEffect(() => () => agent.abortRun(), [agent]);
  useEffect(() => {
    if (assistDown) agent.fail(assistDown);
  }, [assistDown, agent]);

  const thread = useMemo<ChatThread>(
    () => ({
      outDir: store.outDir,
      runtime,
      store,
      send(question, context, model, scope = "passage") {
        const text = question.trim();
        if (!text || runtime.thread.getState().isRunning) return;
        const config: ChatRunConfig = {
          model,
          ...(context?.quote ? { selection: context.quote.slice(0, MAX_SELECTION) } : {}),
          ...(context?.paragraphId ? { paragraphId: context.paragraphId } : {}),
          ...(context?.side ? { side: context.side } : {}),
          scope,
        };
        runtime.thread.append({
          role: "user",
          content: [{ type: "text", text }],
          metadata: { custom: { ...userMeta(context) } },
          runConfig: { custom: { ...config } },
        });
      },
      seedFromExplain(context, explanation) {
        if (store.getSnapshot().status === "broken") return false;
        const thread = runtime.thread;
        if (thread.getState().isRunning) thread.cancelRun();
        // The runtime picks the parent of an append from the messages it last published: the answer is appended under the question only
        // once the question is on the thread, otherwise both land as siblings and the question drops out of the visible branch.
        const before = new Set(thread.getState().messages.map((m) => m.id));
        const off = thread.subscribe(() => {
          const question = thread.getState().messages.find((m) => !before.has(m.id) && m.role === "user");
          if (!question) return;
          off();
          thread.append({ parentId: question.id, role: "assistant", content: [{ type: "text", text: explanation }], startRun: false });
        });
        thread.append({
          role: "user",
          content: [{ type: "text", text: EXPLAIN_QUESTION }],
          metadata: { custom: { ...userMeta(context) } },
          startRun: false,
        });
        return true;
      },
      clear() {
        history.markCleared();
        if (runtime.thread.getState().isRunning) runtime.thread.cancelRun();
        runtime.thread.reset();
        store.clear();
      },
    }),
    [runtime, store, history],
  );

  useEffect(() => {
    onThread(thread);
    return () => onThread(null);
  }, [thread, onThread]);

  return null;
}
