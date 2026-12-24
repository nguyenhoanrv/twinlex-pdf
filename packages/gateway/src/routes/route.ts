// Between HTTP (chat.ts) and the ways to reach a model: a route gets a parsed request, reports text as it arrives, returns the whole answer,
// and throws GatewayError. chat.ts makes both response forms out of that.
// To add a way: write a file that exports a Route and list it in index.ts.
import type { Billing } from "../providers.ts";

export interface Turn {
  role: "user" | "assistant";
  text: string;
}

export interface ChatRequest {
  /** All system messages, joined. */
  system: string | undefined;
  turns: readonly Turn[];
  temperature: number | undefined;
  maxTokens: number | undefined;
  topP: number | undefined;
  /** The self-chosen server; only the custom route gets one. */
  baseUrl: string | undefined;
}

export interface ChatUsage {
  /** All input tokens, cached ones included. */
  promptTokens: number;
  cachedTokens: number;
  /** All output tokens, reasoning included. */
  completionTokens: number;
  reasoningTokens: number;
  /** US dollars; null when the price is unknown or the call used a plan. */
  cost: number | null;
  billing: Billing;
}

export interface ChatAnswer {
  text: string;
  finishReason: "stop" | "length";
  usage: ChatUsage;
}

export interface CallHooks {
  /** Aborted when the client disconnects: stop the call and release everything it holds. */
  signal: AbortSignal;
  /** Called with each piece of answer text (never reasoning), in order; together they are `ChatAnswer.text`. */
  onText(piece: string): void;
}

/** A model name split at its first slash: `openrouter/deepseek/deepseek-chat` is prefix `openrouter`, id `deepseek/deepseek-chat`. */
export interface ModelName {
  prefix: string;
  id: string;
}

export interface Route {
  /** Whether the route answers model names with this prefix. No two routes share one. */
  serves(prefix: string): boolean;
  call(model: ModelName, request: ChatRequest, hooks: CallHooks): Promise<ChatAnswer>;
}
