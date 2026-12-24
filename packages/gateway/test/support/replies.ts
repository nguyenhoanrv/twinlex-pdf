// Answers in each API's own streaming format: the text given in pieces, 10 input tokens, 5 output tokens.
import { crc32 } from "node:zlib";

const SSE = { "content-type": "text/event-stream" };

const events = (list: object[], named = false) =>
  list.map((e) => `${named ? `event: ${(e as { type: string }).type}\n` : ""}data: ${JSON.stringify(e)}\n\n`).join("");

export function completionChunk(delta: object, finish: string | null = null): object {
  return { id: "c", object: "chat.completion.chunk", created: 1, model: "stub", choices: [{ index: 0, delta, finish_reason: finish }] };
}

/** `usage` adds fields such as OpenRouter's billed cost. */
export function completions(pieces: string[], usage: object = {}): Response {
  const last = { ...completionChunk({}), choices: [], usage: { prompt_tokens: 10, completion_tokens: 5, total_tokens: 15, ...usage } };
  const list = [...pieces.map((content) => completionChunk({ role: "assistant", content })), completionChunk({}, "stop"), last];
  return new Response(`${events(list)}data: [DONE]\n\n`, { headers: SSE });
}

export function responses(pieces: string[]): Response {
  const text = pieces.join("");
  const at = { output_index: 0, content_index: 0, item_id: "m1" };
  const item = {
    type: "message",
    id: "m1",
    role: "assistant",
    status: "completed",
    content: [{ type: "output_text", text, annotations: [] }],
  };
  const usage = {
    ...{ input_tokens: 10, output_tokens: 5, total_tokens: 15 },
    ...{ input_tokens_details: { cached_tokens: 0 }, output_tokens_details: { reasoning_tokens: 0 } },
  };
  const list = [
    { type: "response.created", response: { id: "r" } },
    { type: "response.output_item.added", output_index: 0, item: { ...item, content: [], status: "in_progress" } },
    { type: "response.content_part.added", ...at, part: { type: "output_text", text: "", annotations: [] } },
    ...pieces.map((delta) => ({ type: "response.output_text.delta", ...at, delta })),
    { type: "response.output_item.done", output_index: 0, item },
    { type: "response.completed", response: { id: "r", status: "completed", output: [item], usage } },
  ];
  return new Response(events(list, true), { headers: SSE });
}

/** A Responses stream that opens well and then fails, as ChatGPT reports a used-up plan. */
export function failedResponse(code: string, message: string): Response {
  const list = [
    { type: "response.created", response: { id: "r" } },
    { type: "response.failed", response: { id: "r", status: "failed", error: { code, message } } },
  ];
  return new Response(events(list, true), { headers: SSE });
}

export function anthropic(pieces: string[]): Response {
  const usage = { input_tokens: 10, output_tokens: 1, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 };
  const message = {
    id: "m",
    type: "message",
    role: "assistant",
    model: "stub",
    content: [],
    stop_reason: null,
    stop_sequence: null,
    usage,
  };
  const list = [
    { type: "message_start", message },
    { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
    ...pieces.map((text) => ({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text } })),
    { type: "content_block_stop", index: 0 },
    { type: "message_delta", delta: { stop_reason: "end_turn", stop_sequence: null }, usage: { output_tokens: 5 } },
    { type: "message_stop" },
  ];
  return new Response(events(list, true), { headers: SSE });
}

export function google(pieces: string[]): Response {
  const list = pieces.map((text, i) => ({
    candidates: [{ index: 0, content: { role: "model", parts: [{ text }] }, ...(i === pieces.length - 1 && { finishReason: "STOP" }) }],
    usageMetadata: { promptTokenCount: 10, candidatesTokenCount: 5, totalTokenCount: 15 },
  }));
  return new Response(events(list), { headers: SSE });
}

function eventStreamMessage(type: string, payload: object): Buffer {
  const header = (name: string, value: string) => {
    const length = Buffer.alloc(2);
    length.writeUInt16BE(Buffer.byteLength(value));
    return Buffer.concat([Buffer.from([name.length]), Buffer.from(name), Buffer.from([7]), length, Buffer.from(value)]);
  };
  const headers = Buffer.concat([
    header(":message-type", "event"),
    header(":event-type", type),
    header(":content-type", "application/json"),
  ]);
  const body = Buffer.from(JSON.stringify(payload));
  const message = Buffer.alloc(16 + headers.length + body.length);
  message.writeUInt32BE(message.length, 0);
  message.writeUInt32BE(headers.length, 4);
  message.writeUInt32BE(crc32(message.subarray(0, 8)), 8);
  headers.copy(message, 12);
  body.copy(message, 12 + headers.length);
  message.writeUInt32BE(crc32(message.subarray(0, message.length - 4)), message.length - 4);
  return message;
}

/** Bedrock answers in AWS's binary event stream. */
export function bedrock(pieces: string[]): Response {
  const parts = [
    eventStreamMessage("messageStart", { role: "assistant" }),
    ...pieces.map((text) => eventStreamMessage("contentBlockDelta", { contentBlockIndex: 0, delta: { text } })),
    eventStreamMessage("contentBlockStop", { contentBlockIndex: 0 }),
    eventStreamMessage("messageStop", { stopReason: "end_turn" }),
    eventStreamMessage("metadata", { usage: { inputTokens: 10, outputTokens: 5, totalTokens: 15 }, metrics: { latencyMs: 1 } }),
  ];
  return new Response(new Uint8Array(Buffer.concat(parts)), { headers: { "content-type": "application/vnd.amazon.eventstream" } });
}

/** Sends the chunks one by one with a pause, then waits for `signal` without ever finishing (or ends, with `end`). */
export function slowCompletions(pieces: string[], signal: AbortSignal, ending?: string): Response {
  const encoder = new TextEncoder();
  const body = new ReadableStream<Uint8Array>({
    async start(controller) {
      for (const content of pieces) {
        controller.enqueue(encoder.encode(events([completionChunk({ content })])));
        await Bun.sleep(20);
      }
      if (ending === undefined) await new Promise((resolve) => signal.addEventListener("abort", resolve, { once: true }));
      else controller.enqueue(encoder.encode(ending));
      try {
        controller.close();
      } catch {
        // already closed by the disconnect
      }
    },
  });
  return new Response(body, { headers: SSE });
}
