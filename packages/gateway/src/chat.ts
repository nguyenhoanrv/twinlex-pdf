// POST /v1/chat/completions: checks the request, hands it to its route, and writes the answer as OpenAI-style JSON or SSE.
import { GatewayError, toGatewayError } from "./errors.ts";
import { findRoute } from "./routes/index.ts";
import type { ChatAnswer, ChatRequest, ChatUsage, Route, Turn } from "./routes/route.ts";

export interface ParsedRequest {
  model: string;
  stream: boolean;
  request: ChatRequest;
}

const bad = (message: string) => new GatewayError("bad_request", message);

function numberField(body: Record<string, unknown>, name: string, min: number): number | undefined {
  const value = body[name];
  if (value === undefined || value === null) return undefined;
  if (typeof value !== "number" || !Number.isFinite(value) || value < min) throw bad(`${name} phải là số từ ${min} trở lên`);
  return value;
}

/** Message content: a string, or OpenAI's list of parts, of which only text is supported. */
function textOf(content: unknown): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) throw bad("content của mỗi tin nhắn phải là chuỗi hoặc danh sách phần chữ");
  return content
    .map((part: { type?: unknown; text?: unknown } | null) => {
      if (part?.type !== "text" || typeof part.text !== "string") throw bad("chỉ nhận phần nội dung kiểu text");
      return part.text;
    })
    .join("");
}

/** Fields that are not listed in the README are ignored, as OpenAI-compatible servers commonly do. */
export function parseRequest(raw: string): ParsedRequest {
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    throw bad("thân yêu cầu không phải JSON");
  }
  if (typeof data !== "object" || data === null || Array.isArray(data)) throw bad("thân yêu cầu phải là một object JSON");
  const body = data as Record<string, unknown>;
  if (typeof body.model !== "string" || !body.model) throw bad("thiếu model");
  if (body.stream !== undefined && body.stream !== null && typeof body.stream !== "boolean") throw bad("stream phải là true hoặc false");
  if (body.base_url !== undefined && body.base_url !== null && typeof body.base_url !== "string") throw bad("base_url phải là chuỗi");
  if (!Array.isArray(body.messages)) throw bad("thiếu messages");
  const system: string[] = [];
  const turns: Turn[] = [];
  for (const message of body.messages as ({ role?: unknown; content?: unknown } | null)[]) {
    const role = message?.role;
    const text = textOf(message?.content);
    if (role === "system" || role === "developer") system.push(text);
    else if (role === "user" || role === "assistant") turns.push({ role, text });
    else throw bad(`không nhận role ${JSON.stringify(role)}`);
  }
  if (turns.length === 0) throw bad("messages cần ít nhất một tin nhắn của user");
  return {
    model: body.model,
    stream: body.stream === true,
    request: {
      system: system.join("\n\n") || undefined,
      turns,
      temperature: numberField(body, "temperature", 0),
      maxTokens: numberField(body, "max_completion_tokens", 1) ?? numberField(body, "max_tokens", 1),
      topP: numberField(body, "top_p", 0),
      baseUrl: body.base_url || undefined,
    },
  };
}

function usageBody(usage: ChatUsage) {
  return {
    prompt_tokens: usage.promptTokens,
    completion_tokens: usage.completionTokens,
    total_tokens: usage.promptTokens + usage.completionTokens,
    prompt_tokens_details: { cached_tokens: usage.cachedTokens },
    completion_tokens_details: { reasoning_tokens: usage.reasoningTokens },
    cost: usage.cost,
    billing: usage.billing,
  };
}

export function errorResponse(error: GatewayError): Response {
  const wait: Record<string, string> = error.retryAfter === undefined ? {} : { "retry-after": String(Math.ceil(error.retryAfter)) };
  return Response.json(error.toBody(), { status: error.httpStatus, headers: wait });
}

/**
 * Answers one chat request; `signal` is aborted when the client hangs up. A streamed response begins with its first text, so a call that
 * fails before that still gets a proper HTTP status; a later failure arrives as a `data: {"error": …}` line, without `[DONE]`.
 */
export async function handleChat(routes: readonly Route[], raw: string, signal: AbortSignal): Promise<Response> {
  try {
    const { model: name, stream, request } = parseRequest(raw);
    const { route, model } = findRoute(routes, name, request.baseUrl);
    const head = { id: `chatcmpl-${crypto.randomUUID()}`, created: Math.floor(Date.now() / 1000), model: name };
    const call = (onText: (piece: string) => void) => route.call(model, request, { signal, onText });
    if (stream) return await streamAnswer(call, head, signal);
    const answer = await call(() => {});
    return Response.json({
      ...head,
      object: "chat.completion",
      choices: [{ index: 0, message: { role: "assistant", content: answer.text }, finish_reason: answer.finishReason }],
      usage: usageBody(answer.usage),
    });
  } catch (error) {
    return errorResponse(toGatewayError(error));
  }
}

/** Resolves at the first text (or the end) with a response that goes on filling, and rejects when the call fails before that. */
function streamAnswer(
  call: (onText: (piece: string) => void) => Promise<ChatAnswer>,
  head: object,
  signal: AbortSignal,
): Promise<Response> {
  const encoder = new TextEncoder();
  const response = Promise.withResolvers<Response>();
  let body: ReadableStreamDefaultController<Uint8Array> | undefined;
  const write = (data: string) => {
    if (!signal.aborted) body?.enqueue(encoder.encode(`data: ${data}\n\n`));
  };
  const writeChunk = (rest: object) => write(JSON.stringify({ ...head, object: "chat.completion.chunk", ...rest }));
  const writeDelta = (delta: object, finish: ChatAnswer["finishReason"] | null = null) =>
    writeChunk({ choices: [{ index: 0, delta, finish_reason: finish }] });
  const begin = () => {
    if (body) return;
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        body = controller;
      },
    });
    response.resolve(new Response(stream, { headers: { "content-type": "text/event-stream", "cache-control": "no-store" } }));
    writeDelta({ role: "assistant", content: "" });
  };
  const finish = (last: string) => {
    write(last);
    if (!signal.aborted) body?.close();
  };
  call((piece) => {
    begin();
    writeDelta({ content: piece });
  }).then(
    (answer) => {
      begin();
      writeDelta({}, answer.finishReason);
      writeChunk({ choices: [], usage: usageBody(answer.usage) });
      finish("[DONE]");
    },
    (error: unknown) => {
      if (body) finish(JSON.stringify(toGatewayError(error).toBody()));
      else response.reject(error);
    },
  );
  return response.promise;
}
