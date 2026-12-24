// One model call through pi-ai, shared by the API-key and the account route.
import type { Api, AssistantMessage, AuthResult, Message, Model, MutableModels, SimpleStreamOptions } from "@earendil-works/pi-ai";
import { type Environment, secretsOf, TIMEOUT_VAR } from "../environment.ts";
import { classifyProviderFailure, GatewayError } from "../errors.ts";
import { type CallableModel, lowestReasoning, withProviderSort } from "../models.ts";
import { type Billing, CUSTOM_PREFIX } from "../providers.ts";
import type { CallHooks, ChatAnswer, ChatRequest, Turn } from "./route.ts";

/** Without any event from the provider for this long, a call counts as lost. */
const DEFAULT_TIMEOUT_S = 600;
/** One id for the whole run of the gateway: OpenCode Go refuses requests without it. */
const SESSION_ID = crypto.randomUUID();
const LIMIT_FIELDS = new Set(["max_tokens", "max_completion_tokens", "max_output_tokens", "maxTokens", "maxOutputTokens"]);
const OPENAI_STYLE = new Set(["openai-completions", "openai-responses", "azure-openai-responses", "mistral-conversations"]);
/** Parameters some models refuse. Which ones changes with every model release, so the provider's answer decides, once per model. */
const refused = new Map<string, Set<"temperature" | "topP">>();
const REFUSAL = /support|deprecated|not allowed|only the default/i;

export interface PiTarget extends CallableModel {
  models: MutableModels;
  /** Key and headers for this call, already resolved: a missing key or a dead account has been reported before. */
  auth: AuthResult;
  billing: Billing;
  env: Environment;
  /** A last change to the request body, for what the provider asks of this way of paying only. */
  adjustBody?(body: Record<string, unknown>): Record<string, unknown>;
}

function timeoutMs(env: Environment): number {
  const seconds = Number(env[TIMEOUT_VAR] ?? DEFAULT_TIMEOUT_S);
  return (seconds > 0 ? seconds : DEFAULT_TIMEOUT_S) * 1000;
}

function toMessage(turn: Turn, model: Model<Api>): Message {
  const timestamp = Date.now();
  if (turn.role === "user") return { role: "user", content: turn.text, timestamp };
  return {
    role: "assistant",
    content: [{ type: "text", text: turn.text }],
    api: model.api,
    provider: model.provider,
    model: model.id,
    usage: {
      input: 0,
      output: 0,
      cacheRead: 0,
      cacheWrite: 0,
      totalTokens: 0,
      cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 },
    },
    stopReason: "stop",
    timestamp,
  };
}

/** Every secret that could come back in an error of this call. */
function secretsIn(auth: AuthResult, env: Environment): string[] {
  const headers = Object.values(auth.auth.headers ?? {}).flatMap((value) => value?.replace(/^Bearer /, "") || []);
  return [...secretsOf(env), ...headers, ...(auth.auth.apiKey ? [auth.auth.apiKey] : [])];
}

function withoutLimit(part: unknown): object {
  return Object.fromEntries(Object.entries(part ?? {}).filter(([field]) => !LIMIT_FIELDS.has(field)));
}

/**
 * pi-ai sends the model's full answer limit when the caller gives none. OpenRouter reserves credit for all of it, and for an unlisted model it
 * is a guess, so it is taken out where the API works without one. Anthropic's API, and Claude on Bedrock, need it.
 */
function dropDefaultLimit(payload: unknown, model: Model<Api>, listed: boolean): unknown {
  if (OPENAI_STYLE.has(model.api)) return withoutLimit(payload);
  if (listed || model.api === "anthropic-messages") return undefined;
  const body = payload as { config?: object; inferenceConfig?: object };
  if (body.config) return { ...body, config: withoutLimit(body.config) };
  if (body.inferenceConfig && !/anthropic|claude/i.test(model.id)) return { ...body, inferenceConfig: withoutLimit(body.inferenceConfig) };
  return undefined;
}

/** `usage.cost` of a self-chosen server's stream event. pi-ai reads a reported cost only from OpenRouter. */
function reportedCost(event: unknown): number | undefined {
  const cost = (event as { usage?: { cost?: unknown } | null } | null)?.usage?.cost;
  return typeof cost === "number" && Number.isFinite(cost) && cost >= 0 ? cost : undefined;
}

function toAnswer(message: AssistantMessage, { priced, billing }: PiTarget, reported: number | undefined): ChatAnswer {
  const { usage } = message;
  const known = priced || usage.cost.totalFromProvider === true;
  return {
    text: message.content.flatMap((block) => (block.type === "text" ? [block.text] : [])).join(""),
    finishReason: message.stopReason === "length" ? "length" : "stop",
    usage: {
      promptTokens: usage.input + usage.cacheRead + usage.cacheWrite,
      cachedTokens: usage.cacheRead,
      completionTokens: usage.output,
      reasoningTokens: usage.reasoning ?? 0,
      cost: billing === "api" ? (reported ?? (known ? usage.cost.total : null)) : null,
      billing,
    },
  };
}

export async function callWithPi(target: PiTarget, request: ChatRequest, hooks: CallHooks): Promise<ChatAnswer> {
  const { auth, env, models, listed, billing } = target;
  const model = withProviderSort(target.model, env);
  const secrets = secretsIn(auth, env);
  const name = `${model.provider}/${model.id}`;
  const messages = request.turns.map((turn) => toMessage(turn, model));

  for (;;) {
    const dropped = refused.get(name);
    let response: { status: number; headers: Record<string, string> } | undefined;
    let started = false;
    let reported: number | undefined;
    const stalled = new AbortController();
    const limit = timeoutMs(env);
    const watchdog = setTimeout(() => stalled.abort(), limit);
    const options: SimpleStreamOptions = {
      signal: AbortSignal.any([hooks.signal, stalled.signal]),
      temperature: dropped?.has("temperature") ? undefined : request.temperature,
      ...(request.topP !== undefined && !dropped?.has("topP") && { samplingParams: { top_p: request.topP } }),
      maxTokens: request.maxTokens,
      reasoning: lowestReasoning(model),
      sessionId: SESSION_ID,
      cacheRetention: "none", // each request is new text: writing it to a paid cache only adds cost
      maxRetries: 0, // the caller retries
      timeoutMs: limit,
      onResponse: (r) => {
        response = r;
      },
      ...(model.provider === CUSTOM_PREFIX && {
        onProviderStreamEvent: (event) => {
          reported = reportedCost(event) ?? reported;
        },
      }),
      onPayload: (payload, m) => {
        const body = request.maxTokens === undefined ? (dropDefaultLimit(payload, m, listed) ?? payload) : payload;
        return target.adjustBody?.(body as Record<string, unknown>) ?? body;
      },
    };
    let message: AssistantMessage;
    try {
      const stream = models.streamSimple(model, { systemPrompt: request.system, messages }, options);
      for await (const event of stream) {
        watchdog.refresh();
        if (event.type === "text_delta" && event.delta) {
          started = true;
          hooks.onText(event.delta);
        }
      }
      message = await stream.result();
    } finally {
      clearTimeout(watchdog);
    }
    if (message.stopReason !== "error" && message.stopReason !== "aborted") return toAnswer(message, target, reported);
    if (stalled.signal.aborted) throw new GatewayError("network", `nhà cung cấp không trả lời trong ${limit / 1000} giây`);

    const text = message.errorMessage ?? "";
    const failure = classifyProviderFailure({ message: text, response, plan: billing === "plan", secrets });
    if (failure.code === "bad_request" && !started && REFUSAL.test(text)) {
      const culprit = options.temperature !== undefined && /temperature/i.test(text) ? "temperature" : undefined;
      const parameter = culprit ?? (options.samplingParams && /top_?p/i.test(text) ? "topP" : undefined);
      if (parameter) {
        refused.set(name, new Set([...(dropped ?? []), parameter]));
        continue;
      }
    }
    throw failure;
  }
}
