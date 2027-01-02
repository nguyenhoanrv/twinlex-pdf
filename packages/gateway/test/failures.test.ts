import { describe, expect, test } from "bun:test";
import { cleanEnvironment, type Environment } from "../src/environment.ts";
import { classifyProviderFailure, type ErrorCode } from "../src/errors.ts";
import { withoutStack } from "../src/login.ts";
import { redact, redactSignIn } from "../src/redact.ts";
import { startGateway } from "./support/gateway.ts";
import { completions } from "./support/replies.ts";

const classify = (message: string, status?: number, plan = false, headers: Record<string, string> = {}) =>
  classifyProviderFailure({ message, plan, secrets: [], ...(status !== undefined && { response: { status, headers } }) });

describe("error codes", () => {
  const cases: [ErrorCode, string, number | undefined, boolean][] = [
    ["auth", "Incorrect API key provided", 401, false],
    ["auth", "API key not valid. Please pass a valid API key.", 400, false],
    ["auth", "Your team is not allowed to use this", 403, false],
    ["billing", "You exceeded your current quota (insufficient_quota)", 429, false],
    ["billing", "Insufficient Balance", 402, false],
    ["billing", "Your credit balance is too low to access the Anthropic API", 400, false],
    ["billing", "This request requires more credits, or fewer max_tokens. You can only afford 12", 402, false],
    ["plan_limit", "payment required", 402, true],
    ["plan_limit", "subscription_sharing_usage_limit_exceeded: limit", 200, true],
    ["plan_limit", '{"error":{"code":"1308","message":"Usage limit reached for 5 hour"}}', 429, true],
    ["network", "subscription_sharing_usage_unavailable", 503, true],
    ["rate_limit", "Too many requests", 429, false],
    ["rate_limit", "Too many requests", 429, true],
    ["rate_limit", "ThrottlingException: Rate exceeded", undefined, false],
    ["network", "overloaded", 529, false],
    ["network", "Connection error.", undefined, false],
    ["bad_request", "model not found", 404, false],
    ["bad_request", "This model's maximum context length is 8192 tokens", 400, false],
    ["billing", "You're out of extra usage. Add more at claude.ai/settings/usage and keep going.", 400, true],
    ["billing", "Extra usage is required for long context requests.", 429, true],
    ["auth", "OAuth token has been revoked. Please obtain a new token.", 403, true],
    ["bad_request", "Input was flagged by moderation", 403, false],
  ];
  test.each(cases)("%s: %s", (code, message, status, plan) => {
    expect(classify(message, status, plan).code).toBe(code);
  });

  test("a Claude plan's 429 is a plan limit when the plan is used up, and a rate limit otherwise", () => {
    const text = "This request would exceed your account's rate limit. Please try again later.";
    const usedUp = { "anthropic-ratelimit-unified-status": "rejected", "retry-after": "7200" };
    expect(classify(text, 429, true, usedUp)).toMatchObject({ code: "plan_limit", retryAfter: 7200 });
    expect(classify(text, 429, true).code).toBe("rate_limit");
  });

  describe("a daily limit", () => {
    const DAILY = "Rate limit reached for gpt-5-mini on requests per day (RPD): Limit 10000, Used 10000, Requested 1.";

    test("is a rate limit when the provider asks for a short wait, by header or in the text", () => {
      expect(classify(DAILY, 429, false, { "retry-after": "9" })).toMatchObject({ code: "rate_limit", retryAfter: 9 });
      expect(classify(`${DAILY} Please try again in 8.64s.`, 429)).toMatchObject({ code: "rate_limit", retryAfter: 9 });
      expect(classify(`${DAILY} Please try again in 864ms.`, 429)).toMatchObject({ code: "rate_limit", retryAfter: 1 });
      expect(classify(DAILY, 429, true, { "retry-after": "9" }).code).toBe("rate_limit");
    });

    test("stops the run when the wait is long or unknown", () => {
      expect(classify(DAILY, 429, false, { "retry-after": "7200" }).code).toBe("billing");
      expect(classify(`${DAILY} Please try again in 7m12s.`, 429).code).toBe("billing");
      expect(classify(DAILY, 429).code).toBe("billing");
      expect(classify(DAILY, 429, true).code).toBe("plan_limit");
    });

    test("does not hide that the money or the quota is used up", () => {
      const soon = { "retry-after": "9" };
      expect(classify("You exceeded your current quota (insufficient_quota), 50 requests per day", 429, false, soon).code).toBe("billing");
      expect(classify("Insufficient credits. Free models: 50 requests per day", 402, false, soon).code).toBe("billing");
      expect(classify("Usage limit reached: 50 requests per day", 429, true, soon).code).toBe("plan_limit");
    });
  });

  test("the status is read from the message when the stream began with 200", () => {
    expect(classify("OpenAI API error (429): slow down", 200)).toMatchObject({ code: "rate_limit", upstreamStatus: 429 });
  });

  test("retry_after comes from the headers or from Google's text", () => {
    expect(classify("slow", 429, false, { "retry-after": "7" }).retryAfter).toBe(7);
    expect(classify("slow", 429, false, { "retry-after-ms": "1500" }).retryAfter).toBe(1.5);
    const inTenSeconds = classify("slow", 429, false, { "retry-after": new Date(Date.now() + 10_000).toUTCString() }).retryAfter;
    expect(inTenSeconds).toBeGreaterThanOrEqual(8);
    expect(inTenSeconds).toBeLessThanOrEqual(10);
    expect(classify('{"error":{"code":429,"details":[{"retryDelay":"22s"}]}}').retryAfter).toBe(22);
    expect(classify("slow", 429).retryAfter).toBeUndefined();
  });
});

describe("secrets in messages", () => {
  test("known values and key-like text are removed", () => {
    expect(redact('bad key my"secret-1 and my\\"secret-1', ['my"secret-1'])).toBe("bad key *** and ***");
    expect(redact("Incorrect API key provided: sk-proj-abcdefgh1234")).not.toContain("abcdefgh");
    expect(redact("Authorization: Bearer abcdefghijklmnop")).not.toContain("abcdefgh");
  });

  test("a sign-in error loses token responses", () => {
    const text = redactSignIn('token response missing fields: {"access_token":"tok-123","refresh_token":"ref-456"}');
    expect(text).toContain("token response missing fields");
    expect(text).not.toMatch(/tok-123|ref-456/);
  });
});

test("only system variables and provider variables the caller names stay in the environment", () => {
  const env: Environment = {
    ...{ PATH: "/bin", https_proxy: "http://p", AWS_PROFILE: "work", OPENAI_API_KEY: "a", GEMINI_API_KEY: "b", NODE_OPTIONS: "--x" },
    ...{ TWINLEX_GATEWAY_ENV: "OPENAI_API_KEY, NODE_OPTIONS", TWINLEX_CUSTOM_API_KEY: "c" },
  };
  cleanEnvironment(env);
  expect(env).toEqual({
    ...{ PATH: "/bin", https_proxy: "http://p", OPENAI_API_KEY: "a", TWINLEX_CUSTOM_API_KEY: "c" },
    ...{ TWINLEX_GATEWAY_ENV: "OPENAI_API_KEY, NODE_OPTIONS", AWS_MAX_ATTEMPTS: "1", AWS_EC2_METADATA_DISABLED: "true" },
    ...{ NO_PROXY: "localhost,127.0.0.1,::1,[::1]", no_proxy: "localhost,127.0.0.1,::1,[::1]" },
  });
});

describe("a model server on this machine is called without the proxy of the system", () => {
  const closed = "http://127.0.0.1:9";
  const proxies = { HTTP_PROXY: closed, HTTPS_PROXY: closed, ALL_PROXY: closed };
  const cases: Record<string, Record<string, string>> = { "no exceptions": {}, "exceptions of the user": { no_proxy: "intranet.example" } };
  for (const [name, env] of Object.entries(cases)) {
    test(name, async () => {
      const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => completions(["chào"]) });
      const gateway = await startGateway({ ...proxies, ...env, TWINLEX_CUSTOM_API_KEY: "none" });
      try {
        for (const host of ["127.0.0.1", "localhost"]) {
          const { status, body } = await gateway.ask("other/local", { base_url: `http://${host}:${server.port}/v1` });
          expect([status, body.choices?.[0]?.message.content]).toEqual([200, "chào"]);
        }
      } finally {
        await gateway.close();
        await server.stop(true);
      }
    });
  }

  test("the exceptions of the user hold in both spellings, for other machines too", async () => {
    const proxy = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => completions(["qua proxy"]) });
    const isProxied = async (variables: Record<string, string>) => {
      const gateway = await startGateway({ HTTP_PROXY: proxy.url.origin, ...variables, TWINLEX_CUSTOM_API_KEY: "none" });
      const { status } = await gateway.ask("other/local", { base_url: "http://model.invalid/v1" }); // a name that no network has
      await gateway.close();
      return status === 200;
    };
    try {
      expect(await isProxied({})).toBe(true);
      for (const name of ["NO_PROXY", "no_proxy"]) {
        expect(await isProxied({ [name]: "other.invalid" })).toBe(true);
        for (const value of ["*", "model.invalid", "other.invalid, .invalid"]) expect(await isProxied({ [name]: value })).toBe(false);
      }
    } finally {
      await proxy.stop(true);
    }
  });

  test("the exceptions of the user stay", () => {
    for (const env of [{ NO_PROXY: "a.example" }, { NO_PROXY: "b.example", no_proxy: "a.example" }] as Environment[]) {
      cleanEnvironment(env);
      expect(env.no_proxy).toBe("a.example,localhost,127.0.0.1,::1,[::1]");
      expect(env.NO_PROXY).toBe(env.no_proxy);
    }
  });
});

describe("a failed sign-in", () => {
  test("tells the reason without the stack", () => {
    const reason = "Token exchange request failed. details=Error: HTTP request failed. status=503; body=";
    expect(withoutStack(`${reason}; stack=Error: HTTP request failed.\n    at postJson (/$bunfs/root/chunk.js:2:2210)`)).toBe(reason);
    expect(withoutStack(`Error: no answer\n    at login (/$bunfs/root/chunk.js:2:4562)`)).toBe("Error: no answer");
    expect(withoutStack("access denied")).toBe("access denied");
  });
});
