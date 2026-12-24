// Runs the compiled executable (`npm test` builds it first), so the tests see what users get, not only the source.
import { existsSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import type { ErrorBody } from "../../src/errors.ts";

export const EXECUTABLE = path.resolve(
  import.meta.dir,
  "../../dist",
  process.platform === "win32" ? "twinlex-gateway.exe" : "twinlex-gateway",
);
if (!existsSync(EXECUTABLE)) throw new Error("no compiled gateway: run `npm run build --workspace @twinlex/gateway` first");

const BASE_ENV = { PATH: process.env.PATH ?? "", HOME: os.tmpdir() };

export interface ChatBody extends Partial<ErrorBody> {
  model: string;
  choices: { message: { content: string }; finish_reason: string }[];
  usage: { prompt_tokens: number; completion_tokens: number; total_tokens: number; cost: number | null; billing: string };
}

export function spawnGateway(args: string[], env: Record<string, string>, cwd = os.tmpdir()) {
  return Bun.spawn([EXECUTABLE, ...args], { cwd, env: { ...BASE_ENV, ...env }, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
}

export interface Gateway {
  port: number;
  token: string;
  post(body: unknown, options?: { signal?: AbortSignal; token?: string }): Promise<Response>;
  /** One question; `more` adds or replaces request fields. */
  ask(model: string, more?: object): Promise<{ status: number; body: ChatBody }>;
  /** Closes stdin, as the core does when it exits, and returns the exit code and everything printed after the first line. */
  close(): Promise<{ code: number; stderr: string }>;
}

export const MESSAGES = [
  { role: "system", content: "Dịch sang tiếng Việt." },
  { role: "user", content: "hello" },
];

export async function startGateway(env: Record<string, string>, cwd?: string): Promise<Gateway> {
  const child = spawnGateway(["serve"], env, cwd);
  const reader = child.stdout.getReader();
  const { value } = await reader.read();
  if (!value) throw new Error(`gateway did not start: ${await new Response(child.stderr).text()}`);
  const { port, token } = JSON.parse(new TextDecoder().decode(value)) as { port: number; token: string };
  const post: Gateway["post"] = (body, options = {}) =>
    fetch(`http://127.0.0.1:${port}/v1/chat/completions`, {
      method: "POST",
      headers: { authorization: `Bearer ${options.token ?? token}`, "content-type": "application/json" },
      body: typeof body === "string" ? body : JSON.stringify(body),
      signal: options.signal,
    });
  return {
    port,
    token,
    post,
    async ask(model, more = {}) {
      const response = await post({ model, messages: MESSAGES, temperature: 0, ...more });
      return { status: response.status, body: (await response.json()) as ChatBody };
    },
    async close() {
      child.stdin.end();
      return { code: await child.exited, stderr: await new Response(child.stderr).text() };
    },
  };
}

/** Runs a command that ends by itself, with empty stdin. */
export async function runCommand(
  args: string[],
  env: Record<string, string> = {},
): Promise<{ code: number; stdout: string; stderr: string }> {
  const child = spawnGateway(args, env);
  child.stdin.end();
  const [stdout, stderr, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { code, stdout, stderr };
}

/** The `data:` lines of an SSE body, parsed; `[DONE]` stays a string. */
export function sseData(text: string): (Record<string, unknown> | string)[] {
  const lines = text.split("\n").filter((line) => line.startsWith("data: "));
  return lines.map((line) => (line === "data: [DONE]" ? "[DONE]" : JSON.parse(line.slice(6))));
}
