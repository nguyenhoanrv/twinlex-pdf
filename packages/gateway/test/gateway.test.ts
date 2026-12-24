// The compiled executable against a stand-in for the internet: every API kind, the response forms, errors, and which key goes where.
import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { builtinProvider } from "../src/models.ts";
import { ACCOUNTS, PROVIDERS } from "../src/providers.ts";
import { type Gateway, MESSAGES, runCommand, sseData, startGateway } from "./support/gateway.ts";
import { anthropic, bedrock, completions, google, responses, slowCompletions } from "./support/replies.ts";
import { type Seen, startUpstream, type Upstream } from "./support/upstream.ts";

const SECRETS = {
  ...{ OPENAI_API_KEY: "sk-openai-key-1", OPENROUTER_API_KEY: "openrouter-key-1", ANTHROPIC_API_KEY: "anthropic-key-1" },
  ...{ GEMINI_API_KEY: "gemini-key-1", MISTRAL_API_KEY: "mistral-key-1", DEEPSEEK_API_KEY: "deepseek-key-1" },
  ...{ OPENCODE_API_KEY: "opencode-key-1", GOOGLE_CLOUD_API_KEY: "vertex-key-1", AWS_BEARER_TOKEN_BEDROCK: "bedrock-key-1" },
  AZURE_OPENAI_API_KEY: "azure-key-1",
};
const SETTINGS = { ...SECRETS, AWS_REGION: "us-east-1", AZURE_OPENAI_RESOURCE_NAME: "twinlex-test" };
const PIECES = ["xin ", "chào ", "{v1}"];
const ANSWER = PIECES.join("");
const FLASH = "deepseek/deepseek-flash";

let upstream: Upstream;
let gateway: Gateway;
const last = (): Seen => upstream.requests.at(-1)!;
/** Another gateway for one test, given only these provider variables. */
const startWith = (provider: Record<string, string>, more: Record<string, string> = {}) =>
  startGateway({ ...upstream.env, ...provider, TWINLEX_GATEWAY_ENV: Object.keys(provider).join(","), ...more });

beforeAll(async () => {
  upstream = startUpstream();
  gateway = await startWith(SETTINGS, { TWINLEX_CUSTOM_API_KEY: "custom-key-1" });
});
afterAll(async () => {
  await gateway?.close();
  upstream?.stop();
});
beforeEach(() => {
  upstream.requests.length = 0;
  upstream.connections.length = 0;
  upstream.reply = () => completions(PIECES);
});

describe("each API kind works in the executable", () => {
  const kinds: Record<string, { provider: string; key: string; host: string; reply: (pieces: string[]) => Response }> = {
    "openai-completions": { provider: "deepseek", key: SECRETS.DEEPSEEK_API_KEY, host: "api.deepseek.com", reply: completions },
    "openai-responses": { provider: "openai", key: SECRETS.OPENAI_API_KEY, host: "api.openai.com", reply: responses },
    "azure-openai-responses": {
      ...{ provider: "azure", key: SECRETS.AZURE_OPENAI_API_KEY, host: "twinlex-test.openai.azure.com", reply: responses },
    },
    "anthropic-messages": { provider: "anthropic", key: SECRETS.ANTHROPIC_API_KEY, host: "api.anthropic.com", reply: anthropic },
    "google-generative-ai": {
      ...{ provider: "google", key: SECRETS.GEMINI_API_KEY, host: "generativelanguage.googleapis.com", reply: google },
    },
    "google-vertex": { provider: "google-vertex", key: SECRETS.GOOGLE_CLOUD_API_KEY, host: "aiplatform.googleapis.com", reply: google },
    "mistral-conversations": { provider: "mistral", key: SECRETS.MISTRAL_API_KEY, host: "api.mistral.ai", reply: completions },
    "bedrock-converse-stream": {
      ...{
        provider: "amazon-bedrock",
        key: SECRETS.AWS_BEARER_TOKEN_BEDROCK,
        host: "bedrock-runtime.us-east-1.amazonaws.com",
        reply: bedrock,
      },
    },
  };

  test("the list has every API kind of the open providers", () => {
    const used = new Set(
      PROVIDERS.flatMap((p) =>
        builtinProvider(p.id)
          .getModels()
          .map((m) => m.api as string),
      ),
    );
    expect(Object.keys(kinds).sort()).toEqual([...used].sort());
  });

  test.each(Object.entries(kinds))("%s", async (api, { provider, key, host, reply }) => {
    const entry = PROVIDERS.find((p) => p.id === provider)!;
    const model = builtinProvider(provider)
      .getModels()
      .find((m) => m.api === api && !m.baseUrl.includes("eu-central-1"))!;
    upstream.reply = () => reply(PIECES);
    const { status, body } = await gateway.ask(`${entry.prefix}/${model.id}`);
    expect({ status, error: body.error }).toEqual({ status: 200, error: undefined });
    expect(body.choices[0]).toMatchObject({ message: { content: ANSWER }, finish_reason: "stop" });
    expect(body.usage).toMatchObject({ prompt_tokens: 10, completion_tokens: 5, total_tokens: 15, billing: "api" });
    expect(upstream.requests.length).toBe(1);
    expect(last().host).toBe(host);
    expect(last().body).toContain("Dịch sang tiếng Việt.");
    const sent = JSON.stringify(last());
    expect(sent).toContain(key);
    for (const other of Object.values(SECRETS)) if (other !== key) expect(sent).not.toContain(other);
    expect(last().headers["user-agent"]).not.toMatch(/\bpi\/\d/);
  });
});

describe("requests", () => {
  test("no answer limit is made up, and the caller's limit is passed on", async () => {
    await gateway.ask("openrouter/deepseek/deepseek-chat");
    expect(Object.keys(last().json).filter((k) => /max/.test(k))).toEqual([]);
    await gateway.ask("openrouter/deepseek/deepseek-chat", { max_tokens: 77 });
    expect(last().json.max_tokens ?? last().json.max_completion_tokens).toBe(77);
  });

  test("OpenRouter gets the provider sort, and its billed cost is reported", async () => {
    upstream.reply = () => completions(PIECES, { cost: 0.0123, is_byok: false });
    const { body } = await gateway.ask("openrouter/deepseek/deepseek-chat");
    expect(last().json.provider).toEqual({ sort: "throughput" });
    expect(body.usage.cost).toBeCloseTo(0.0123, 10);
  });

  test("OpenRouter's Claude models use the common API, so the sort and the cost work there too", async () => {
    const claude = builtinProvider("openrouter")
      .getModels()
      .find((m) => m.api === "anthropic-messages")!;
    upstream.reply = () => completions(PIECES, { cost: 0.5, is_byok: false });
    const { body } = await gateway.ask(`openrouter/${claude.id}`);
    expect(last().path).toBe("/api/v1/chat/completions");
    expect(last().json.provider).toEqual({ sort: "throughput" });
    expect(body.usage.cost).toBe(0.5);
  });

  test("TWINLEX_PROVIDER_SORT changes the sort, `default` leaves it out, a wrong value is refused", async () => {
    const withSort = async (sort: string) => {
      const other = await startWith({ OPENROUTER_API_KEY: "openrouter-key-1" }, { TWINLEX_PROVIDER_SORT: sort });
      const { status } = await other.ask("openrouter/deepseek/deepseek-chat");
      await other.close();
      return status;
    };
    expect(await withSort("price")).toBe(200);
    expect(last().json.provider).toEqual({ sort: "price" });
    expect(await withSort("default")).toBe(200);
    expect(last().json.provider).toBeUndefined();
    expect(await withSort("fastest")).toBe(400);
  });

  test("a model the catalog does not know is called with an unknown cost", async () => {
    const { status, body } = await gateway.ask("deepseek/deepseek-chat");
    expect(status).toBe(200);
    expect(last().json.model).toBe("deepseek-chat");
    expect(body.usage.cost).toBeNull();
  });

  test("a self-chosen server's reported cost counts when it is a number from zero up; other providers' does not", async () => {
    const costOf = async (model: string, cost: unknown, extra: object = {}) => {
      upstream.reply = () => completions(PIECES, { cost });
      return (await gateway.ask(model, extra)).body.usage.cost;
    };
    const custom = { base_url: "https://api.groq.com/v1" };
    expect(await costOf("other/llama", 0.0123, custom)).toBe(0.0123);
    expect(await costOf("openai/llama", 0, custom)).toBe(0);
    for (const wrong of [-1, "0.5", null, undefined]) expect(await costOf("other/llama", wrong, custom)).toBeNull();
    expect(await costOf("deepseek/some-new-model", 0.0123)).toBeNull();
  });

  test("a listed model costs what the catalog says", async () => {
    const { body } = await gateway.ask(FLASH);
    const { cost } = builtinProvider("deepseek")
      .getModels()
      .find((m) => m.id === "deepseek-flash")!;
    expect(body.usage.cost).toBeCloseTo((10 * cost.input + 5 * cost.output) / 1e6, 12);
  });

  test("OpenCode Go gets a session id that stays the same during the run, and a plan has no cost", async () => {
    const model = builtinProvider("opencode-go")
      .getModels()
      .find((m) => m.api === "openai-completions")!;
    const first = await gateway.ask(`opencode-go/${model.id}`);
    const session = last().headers["x-opencode-session"];
    await gateway.ask(`opencode-go/${model.id}`);
    expect(session).toBeTruthy();
    expect(last().headers["x-opencode-session"]).toBe(session!);
    expect(first.body.usage).toMatchObject({ cost: null, billing: "plan" });
  });

  test("a parameter the model refuses is left out from then on", async () => {
    upstream.reply = (request) =>
      "temperature" in request.json
        ? Response.json({ error: { message: "Unsupported parameter: 'temperature' is not supported with this model." } }, { status: 400 })
        : completions(PIECES);
    expect((await gateway.ask("deepseek/picky-model")).status).toBe(200);
    expect(upstream.requests.length).toBe(2);
    expect((await gateway.ask("deepseek/picky-model")).status).toBe(200);
    expect(upstream.requests.length).toBe(3);
  });

  test("wrong requests are refused before anything is sent", async () => {
    const wrong = [
      "not json",
      { messages: MESSAGES },
      { model: "openai/x", messages: [] },
      { model: "openai/x", messages: [{ role: "tool", content: "x" }] },
      { model: "openai/x", messages: [{ role: "user", content: [{ type: "image_url" }] }] },
      { model: "openai/x", messages: MESSAGES, temperature: "0" },
      { model: "nobody/x", messages: MESSAGES },
      { model: "github-copilot/x", messages: MESSAGES },
      { model: "openai/x", messages: MESSAGES, base_url: "file:///etc" },
      { model: "chatgpt/x", messages: MESSAGES, base_url: "https://api.groq.com/v1" },
    ];
    for (const body of wrong) {
      const response = await gateway.post(body);
      expect(response.status).toBe(400);
      expect(await response.json()).toMatchObject({ error: { code: "bad_request" } });
    }
    expect(upstream.connections).toEqual([]);
  });
});

describe("streaming", () => {
  const streamed = { model: FLASH, messages: MESSAGES, stream: true };

  test("pieces arrive as chunks, then the usage, then [DONE]", async () => {
    const response = await gateway.post(streamed);
    expect(response.headers.get("content-type")).toBe("text/event-stream");
    const data = sseData(await response.text());
    expect(data.pop()).toBe("[DONE]");
    expect(data.pop()).toMatchObject({ choices: [], usage: { prompt_tokens: 10, completion_tokens: 5 } });
    const choices = (data as { choices: { delta: { content?: string }; finish_reason: string | null }[] }[]).map((d) => d.choices[0]!);
    expect(choices.at(-1)?.finish_reason).toBe("stop");
    expect(choices.map((c) => c.delta.content ?? "").join("")).toBe(ANSWER);
  });

  test("a failure before the first text has its own HTTP status", async () => {
    upstream.reply = () => Response.json({ error: { message: "slow down" } }, { status: 429, headers: { "retry-after": "3" } });
    const response = await gateway.post(streamed);
    expect(response.status).toBe(429);
    expect(response.headers.get("retry-after")).toBe("3");
    expect(await response.json()).toMatchObject({ error: { code: "rate_limit", retry_after: 3, upstream_status: 429 } });
    expect(upstream.requests.length).toBe(1); // the gateway itself does not retry
  });

  test("a failure after the first text arrives as an error line without [DONE]", async () => {
    upstream.reply = (_, signal) => slowCompletions(["xin "], signal, 'data: {"error":{"message":"overloaded","code":503}}\n\n');
    const response = await gateway.post(streamed);
    expect(response.status).toBe(200);
    const data = sseData(await response.text());
    expect(data).not.toContain("[DONE]");
    expect(data.at(-1)).toMatchObject({ error: { code: "network" } });
  });

  test.each([true, false])("hanging up cancels the provider's call (stream: %p)", async (stream) => {
    upstream.reply = (_, signal) => slowCompletions(["xin ", "chào "], signal);
    const client = new AbortController();
    const pending = gateway
      .post({ ...streamed, stream }, { signal: client.signal })
      .then((response) => response.text())
      .catch(() => "aborted");
    for (let i = 0; i < 200 && upstream.requests.length === 0; i++) await Bun.sleep(10);
    await Bun.sleep(100);
    expect(last().aborted).toBe(false);
    client.abort();
    expect(await pending).toBe("aborted");
    for (let i = 0; i < 100 && !last().aborted; i++) await Bun.sleep(20);
    expect(last().aborted).toBe(true);
  });

  test("a provider that goes silent is given up as a network error", async () => {
    const other = await startWith({ DEEPSEEK_API_KEY: "deepseek-key-1" }, { TWINLEX_GATEWAY_TIMEOUT_S: "0.5" });
    upstream.reply = (_, signal) => slowCompletions(["xin "], signal);
    expect(await other.ask(FLASH)).toMatchObject({ status: 502, body: { error: { code: "network" } } });
    await other.close();
  });
});

describe("keys", () => {
  test("a missing or wrong gateway token gives 401", async () => {
    for (const token of ["", "x".repeat(64)]) {
      const response = await gateway.post({ model: FLASH, messages: MESSAGES }, { token });
      expect(response.status).toBe(401);
      expect(await response.json()).toMatchObject({ error: { code: "gateway_token" } });
    }
    expect(upstream.connections).toEqual([]);
  });

  test("a web page cannot call the gateway: no CORS header, not even for a preflight or with the right token", async () => {
    const url = `http://127.0.0.1:${gateway.port}/v1/chat/completions`;
    const page = { origin: "https://evil.example", "sec-fetch-site": "cross-site" };
    const preflight = { ...page, "access-control-request-method": "POST", "access-control-request-headers": "authorization,content-type" };
    const token = { authorization: `Bearer ${gateway.token}` };
    const body = JSON.stringify({ model: FLASH, messages: MESSAGES });
    // What a page can send without a preflight: text/plain and no Authorization header.
    const simple = { ...page, "content-type": "text/plain" };
    const answers = {
      preflight: await fetch(url, { method: "OPTIONS", headers: preflight }),
      get: await fetch(url, { headers: page }),
      post: await fetch(url, { method: "POST", headers: simple, body }),
    };
    expect(Object.values(answers).map((r) => r.status)).toEqual([401, 401, 401]);
    expect(upstream.connections).toEqual([]);
    const withToken = [
      await fetch(url, { method: "OPTIONS", headers: { ...preflight, ...token } }),
      await fetch(url, { method: "POST", headers: { ...page, ...token }, body }),
    ];
    expect(withToken.map((r) => r.status)).toEqual([404, 200]);
    for (const response of [...Object.values(answers), ...withToken]) {
      expect([...response.headers.keys()].filter((name) => name.startsWith("access-control-"))).toEqual([]);
    }
  });

  test("it listens on the loopback address only", async () => {
    const others = Object.values(os.networkInterfaces()).flatMap((list) => list ?? []);
    const reachable = await Promise.all(
      others
        .filter((a) => a.address !== "127.0.0.1" && !a.address.startsWith("fe80:"))
        .map(async ({ address, family }) => {
          const host = family === "IPv6" ? `[${address}]` : address;
          const answer = await fetch(`http://${host}:${gateway.port}/`, { signal: AbortSignal.timeout(2000) }).catch(() => undefined);
          return answer && host;
        }),
    );
    expect(reachable.filter(Boolean)).toEqual([]);
    expect((await fetch(`http://127.0.0.1:${gateway.port}/`)).status).toBe(401);
  });

  test("a self-chosen server gets only its own key", async () => {
    for (const model of ["other/llama", "openai/llama", "llama"]) {
      const { status, body } = await gateway.ask(model, { base_url: "https://api.groq.com/v1/" });
      expect(status).toBe(200);
      expect(body.usage.cost).toBeNull();
      expect(last()).toMatchObject({ host: "api.groq.com", path: "/v1/chat/completions", json: { model: "llama" } });
      expect(last().headers.authorization).toBe("Bearer custom-key-1");
      for (const key of Object.values(SECRETS)) expect(JSON.stringify(last())).not.toContain(key);
    }
  });

  test("a self-chosen server without a key does not get the OpenAI key instead", async () => {
    const other = await startWith({ OPENAI_API_KEY: "sk-openai-key-1" });
    expect((await other.ask("other/llama", { base_url: "https://api.groq.com/v1" })).status).toBe(200);
    expect(JSON.stringify(last())).not.toContain("sk-openai-key-1");
    await other.close();
  });

  test("cloud settings of the machine send nothing unless the caller names them", async () => {
    const dir = mkdtempSync(path.join(os.tmpdir(), "twinlex-cwd-"));
    // A dotenv file in the working directory is as foreign as the machine's variables.
    writeFileSync(path.join(dir, ".env"), "TWINLEX_GATEWAY_ENV=GROQ_API_KEY\nGROQ_API_KEY=from-dotenv\n");
    const machine = {
      AWS_PROFILE: "work",
      AWS_ACCESS_KEY_ID: "id",
      AWS_SECRET_ACCESS_KEY: "secret-1",
      HF_TOKEN: "hf-1",
      OPENAI_API_KEY: "sk-1",
    };
    const other = await startGateway({ ...upstream.env, ...machine }, dir);
    const bedrockModel = builtinProvider("amazon-bedrock").getModels()[0]!.id;
    for (const model of [`bedrock/${bedrockModel}`, "openai/gpt-4o-mini", "huggingface/x", "groq/x"]) {
      expect(await other.ask(model)).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
    }
    await other.close();
    rmSync(dir, { recursive: true });
    expect(upstream.connections).toEqual([]);
  });

  test("a key never comes back in an error", async () => {
    upstream.reply = () => Response.json({ error: { message: "Incorrect API key provided: deepseek-key-1" } }, { status: 401 });
    const { status, body } = await gateway.ask(FLASH);
    expect(status).toBe(401);
    expect(body.error?.message).toContain("Incorrect API key");
    expect(JSON.stringify(body)).not.toContain("deepseek-key-1");
  });

  test("a token of a Claude plan is refused as an Anthropic key", async () => {
    const other = await startWith({ ANTHROPIC_API_KEY: "sk-ant-oat01-abcdefgh" });
    expect(await other.ask("anthropic/claude-haiku-4-5")).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
    await other.close();
    expect(upstream.connections).toEqual([]);
  });
});

test("the gateway exits when stdin closes and has printed nothing on stderr", async () => {
  const other = await startWith({});
  expect(await other.close()).toEqual({ code: 0, stderr: "" });
});

describe("catalog", () => {
  const catalog = async (args: string[], provider: Record<string, string> = {}) => {
    const settings = { ...upstream.env, ...provider, TWINLEX_GATEWAY_ENV: Object.keys(provider).join(",") };
    const { code, stdout } = await runCommand(["catalog", ...args], settings);
    return { code, data: JSON.parse(stdout) };
  };
  const ids = (data: { models: { id: string }[] }) => data.models.map((m) => m.id);

  test("lists the providers, and the models of one of them with prices", async () => {
    const { data } = await catalog(["--provider", "openrouter"]);
    expect(data.providers.length).toBe(PROVIDERS.length + ACCOUNTS.length + 1); // and the self-chosen server
    expect(data.source).toBe("registry");
    const model = data.models.find((m: { id: string }) => m.id === "openrouter/deepseek/deepseek-chat");
    expect(model.price_in).toBeGreaterThan(0);
    expect(upstream.connections).toEqual([]);
  });

  test("--live asks the provider, with its key only", async () => {
    upstream.reply = () => Response.json({ data: [{ id: "deepseek-flash" }, { id: "brand-new" }] });
    const { data } = await catalog(["--provider", "deepseek", "--live"], { DEEPSEEK_API_KEY: "deepseek-key-1" });
    expect(ids(data)).toEqual(["deepseek/deepseek-flash", "deepseek/brand-new"]);
    expect(data.models[1]).toMatchObject({ price_in: null, chat: null });
    expect(last().headers.authorization).toBe("Bearer deepseek-key-1");
  });

  test("--live on a self-chosen server uses the base URL, and a page that is no list is an error", async () => {
    upstream.reply = () => Response.json({ data: [{ id: "llama" }] });
    const args = ["--provider", "other", "--live", "--base-url", "https://api.groq.com/v1"];
    expect(ids((await catalog(args)).data)).toEqual(["other/llama"]);
    expect(last().path).toBe("/v1/models");
    expect(last().headers.authorization).toBeUndefined();
    upstream.reply = () => new Response("<html>");
    expect(await catalog(args)).toMatchObject({ code: 1, data: { error: { code: "bad_request" } } });
  });
});
