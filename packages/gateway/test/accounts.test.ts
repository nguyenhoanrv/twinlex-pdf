// Accounts: the token file, sign-in, refresh between processes. SuperGrok stands for all of them: its sign-in needs no browser.
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import type { Credential } from "@earendil-works/pi-ai";
import { AccountsStore } from "../src/accounts-store.ts";
import { builtinProvider } from "../src/models.ts";
import { type Gateway, runCommand, spawnGateway, startGateway } from "./support/gateway.ts";
import { anthropic, completions, responses } from "./support/replies.ts";
import { type Seen, startUpstream, type Upstream } from "./support/upstream.ts";

const grok = builtinProvider("xai").getModels()[0]!;
const MODEL = `supergrok/${grok.id}`;
const WITH_API_KEY = { XAI_API_KEY: "xai-key-1", TWINLEX_GATEWAY_ENV: "XAI_API_KEY" };
const answer = () => (grok.api === "openai-responses" ? responses(["chào"]) : completions(["chào"]));

let upstream: Upstream;
let dir: string;
let file: string;
let settings: Record<string, string>;
let gateways: Gateway[];

const tokens = (expires: number): Credential => ({ type: "oauth", access: "access-old", refresh: "refresh-old", expires });
const store = () => new AccountsStore(file);
const saved = () => JSON.parse(readFileSync(file, "utf8")).accounts.xai;
const refreshes = (): Seen[] => upstream.requests.filter((r) => r.path === "/oauth2/token");
const start = async (more: Record<string, string> = {}) => {
  const gateway = await startGateway({ ...settings, ...more });
  gateways.push(gateway);
  return gateway;
};

beforeAll(() => {
  upstream = startUpstream();
});
afterAll(() => upstream?.stop());
beforeEach(() => {
  dir = mkdtempSync(path.join(os.tmpdir(), "twinlex-accounts-"));
  file = path.join(dir, "deep", "accounts.json");
  settings = { ...upstream.env, TWINLEX_ACCOUNTS_FILE: file };
  gateways = [];
  upstream.requests.length = 0;
  upstream.reply = answer;
});
afterEach(async () => {
  await Promise.all(gateways.map((g) => g.close()));
  rmSync(dir, { recursive: true, force: true });
});

test("two processes with one expired token refresh it once", async () => {
  await store().modify("xai", async () => tokens(Date.now() - 1000));
  upstream.reply = async (request) => {
    if (request.path !== "/oauth2/token") return answer();
    // Like a real server: a refresh token works once.
    if (refreshes().length > 1) return Response.json({ error: "invalid_grant" }, { status: 400 });
    await Bun.sleep(300); // long enough for every other call to be waiting
    return Response.json({ access_token: "access-new", refresh_token: "refresh-new", expires_in: 3600 });
  };
  const both = [await start(), await start()];
  const answers = await Promise.all(both.flatMap((gateway) => Array.from({ length: 6 }, () => gateway.ask(MODEL))));
  expect(answers.map((a) => a.status)).toEqual(Array(12).fill(200));
  expect(refreshes().length).toBe(1);
  const calls = upstream.requests.filter((r) => r.host === "api.x.ai");
  expect(calls.length).toBe(12);
  expect(new Set(calls.map((r) => r.headers.authorization))).toEqual(new Set(["Bearer access-new"]));
  expect(saved().credential).toMatchObject({ access: "access-new", refresh: "refresh-new" });
  expect(answers[0]?.body.usage).toMatchObject({ cost: null, billing: "plan" });
});

test("a refresh the provider refuses for good ends the sign-in, and nothing falls back to an API key", async () => {
  await store().modify("xai", async () => tokens(Date.now() - 1000));
  upstream.reply = () => Response.json({ error: "invalid_grant", error_description: "refresh-old revoked" }, { status: 400 });
  const gateway = await start(WITH_API_KEY);
  for (let i = 0; i < 2; i++) {
    const { status, body } = await gateway.ask(MODEL);
    expect({ status, code: body.error?.code }).toEqual({ status: 401, code: "auth" });
    expect(body.error?.message).toContain("hết hạn");
    expect(JSON.stringify(body)).not.toContain("refresh-old");
  }
  expect(refreshes().length).toBe(1);
  expect(upstream.requests.every((r) => r.host === "auth.x.ai")).toBe(true);
  expect(saved()).toEqual({ expired: true });
});

test("a refresh that fails for a moment keeps the tokens", async () => {
  await store().modify("xai", async () => tokens(Date.now() - 1000));
  upstream.reply = () => Response.json({ error: "server_error" }, { status: 503 });
  expect(await (await start()).ask(MODEL)).toMatchObject({ status: 502, body: { error: { code: "network" } } });
  expect(saved().credential.refresh).toBe("refresh-old");
});

describe("a sign-in the provider ended before its token ran out", () => {
  const refused = () => Response.json({ error: { message: "The access token has been revoked" } }, { status: 401 });
  const calls = () => upstream.requests.filter((r) => r.host === "api.x.ai");
  const state = async () => {
    const { stdout } = await runCommand(["accounts"], settings);
    const list = JSON.parse(stdout).accounts as { id: string; signed_in: boolean; expired: boolean }[];
    const { signed_in, expired } = list.find((a) => a.id === "supergrok")!;
    return { signed_in, expired };
  };
  beforeEach(() => store().modify("xai", async () => tokens(Date.now() + 3_600_000)));

  test("is refreshed once for all calls, which then succeed", async () => {
    upstream.reply = async (request) => {
      if (request.path !== "/oauth2/token") return request.headers.authorization === "Bearer access-new" ? answer() : refused();
      if (refreshes().length > 1) return Response.json({ error: "invalid_grant" }, { status: 400 });
      await Bun.sleep(300);
      return Response.json({ access_token: "access-new", refresh_token: "refresh-new", expires_in: 3600 });
    };
    const gateway = await start();
    const answers = await Promise.all(Array.from({ length: 6 }, () => gateway.ask(MODEL)));
    expect(answers.map((a) => a.status)).toEqual(Array(6).fill(200));
    expect(refreshes().length).toBe(1);
    expect(await state()).toEqual({ signed_in: true, expired: false });
  });

  test("is over when the refresh is refused, and shown as such", async () => {
    upstream.reply = (request) =>
      request.path === "/oauth2/token" ? Response.json({ error: "invalid_grant" }, { status: 400 }) : refused();
    const gateway = await start(WITH_API_KEY);
    for (let i = 0; i < 2; i++) {
      const { status, body } = await gateway.ask(MODEL);
      expect({ status, code: body.error?.code }).toEqual({ status: 401, code: "auth" });
      expect(body.error?.message).toContain("hết hạn");
    }
    expect({ calls: calls().length, refreshes: refreshes().length }).toEqual({ calls: 1, refreshes: 1 });
    expect(await state()).toEqual({ signed_in: false, expired: true });
  });

  test("is over when a fresh token is refused too", async () => {
    upstream.reply = (request) =>
      request.path === "/oauth2/token"
        ? Response.json({ access_token: "access-new", refresh_token: "refresh-new", expires_in: 3600 })
        : refused();
    const { status, body } = await (await start()).ask(MODEL);
    expect({ status, code: body.error?.code }).toEqual({ status: 401, code: "auth" });
    expect({ calls: calls().length, refreshes: refreshes().length }).toEqual({ calls: 2, refreshes: 1 });
    expect(await state()).toEqual({ signed_in: false, expired: true });
  });

  test("keeps its tokens when the refresh fails for a moment, but the call is an auth error", async () => {
    upstream.reply = (request) => (request.path === "/oauth2/token" ? new Response("busy", { status: 503 }) : refused());
    expect(await (await start()).ask(MODEL)).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
    expect(saved().credential.refresh).toBe("refresh-old");
  });

  test("is not assumed from any other 403, which can come from a firewall", async () => {
    upstream.reply = () => new Response("Access denied", { status: 403 });
    expect(await (await start()).ask(MODEL)).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
    expect(refreshes()).toEqual([]);
    expect(await state()).toEqual({ signed_in: true, expired: false });
  });
});

test("an account that is not signed in is an auth error, even with an API key of the same provider", async () => {
  const gateway = await start(WITH_API_KEY);
  expect(await gateway.ask(MODEL)).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
  expect(upstream.requests).toEqual([]);
});

describe("Claude", () => {
  const ID = "claude-haiku-4-5";
  const API_KEY = { ANTHROPIC_API_KEY: "anthropic-key-1", TWINLEX_GATEWAY_ENV: "ANTHROPIC_API_KEY" };
  const signIn = (expires: number) =>
    store().modify("anthropic", async () => ({ type: "oauth", access: "sk-ant-oat01-account", refresh: "sk-ant-ort01-account", expires }));

  test("claude/ calls with the account's token as Claude Code, anthropic/ only with the API key", async () => {
    await signIn(Date.now() + 3_600_000);
    const gateway = await start(API_KEY);
    upstream.reply = () => anthropic(["chào"]);

    const plan = await gateway.ask(`claude/${ID}`);
    expect(plan.status).toBe(200);
    expect(plan.body.usage).toMatchObject({ cost: null, billing: "plan" });
    const byPlan = upstream.requests.at(-1)!;
    expect(byPlan.headers.authorization).toBe("Bearer sk-ant-oat01-account");
    expect(byPlan.headers["user-agent"]).toStartWith("claude-cli/");
    expect(byPlan.headers["anthropic-beta"]).toContain("oauth-2025-04-20");
    expect(JSON.stringify(byPlan.json.system)).toContain("Dịch sang tiếng Việt.");
    expect(JSON.stringify(byPlan)).not.toContain("anthropic-key-1");

    const key = await gateway.ask(`anthropic/${ID}`);
    expect(key.body.usage.billing).toBe("api");
    expect(key.body.usage.cost).toBeGreaterThan(0);
    const byKey = upstream.requests.at(-1)!;
    expect(byKey.headers["x-api-key"]).toBe("anthropic-key-1");
    expect(byKey.headers["user-agent"]).toStartWith("Twinlex/");
    expect(JSON.stringify(byKey)).not.toMatch(/sk-ant-oat|Claude Code/);
  });

  test("neither stands in for the other when one is missing", async () => {
    const onlyKey = await start(API_KEY);
    expect(await onlyKey.ask(`claude/${ID}`)).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
    await signIn(Date.now() + 3_600_000);
    const onlyAccount = await start();
    expect(await onlyAccount.ask(`anthropic/${ID}`)).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
    expect(upstream.requests).toEqual([]);
  });

  test("a used-up plan, required extra usage and a revoked sign-in have their own codes; only the revoked one is looked into", async () => {
    await signIn(Date.now() + 3_600_000);
    const gateway = await start(API_KEY);
    const failure = (status: number, message: string, headers = {}) => {
      upstream.reply = () => Response.json({ type: "error", error: { type: "invalid_request_error", message } }, { status, headers });
      return gateway.ask(`claude/${ID}`);
    };
    const usedUp = await failure(429, "exceeds your account's rate limit", { "anthropic-ratelimit-unified-status": "rejected" });
    expect(usedUp).toMatchObject({ status: 402, body: { error: { code: "plan_limit" } } });
    const extra = await failure(400, "You're out of extra usage. Add more at claude.ai/settings/usage and keep going.");
    expect(extra).toMatchObject({ status: 402, body: { error: { code: "billing" } } });
    expect(upstream.requests.length).toBe(2);
    expect(await failure(403, "OAuth token has been revoked")).toMatchObject({ status: 401, body: { error: { code: "auth" } } });
    expect(upstream.requests.slice(2).map((r) => r.host)).toEqual(["api.anthropic.com", "platform.claude.com"]);
  });

  test("a revoked refresh token ends the sign-in", async () => {
    await signIn(Date.now() - 1000);
    upstream.reply = () => Response.json({ error: "invalid_grant", error_description: "Refresh token not found" }, { status: 400 });
    const { status, body } = await (await start(API_KEY)).ask(`claude/${ID}`);
    expect({ status, code: body.error?.code }).toEqual({ status: 401, code: "auth" });
    expect(upstream.requests.map((r) => r.host)).toEqual(["platform.claude.com"]);
  });

  test("login takes the pasted address and exchanges it for tokens; the account's models can be listed", async () => {
    upstream.reply = (request) =>
      request.host === "platform.claude.com"
        ? Response.json({ access_token: "sk-ant-oat01-new", refresh_token: "sk-ant-ort01-new", expires_in: 3600 })
        : Response.json({ data: [{ id: ID, display_name: "Claude Haiku 4.5" }] });
    const child = spawnGateway(["login", "claude"], settings);
    const reader = child.stdout.getReader();
    let output = "";
    while (!output.includes("paste_allowed")) output += new TextDecoder().decode((await reader.read()).value);
    const url = new URL(JSON.parse(output.split("\n").find((line) => line.includes("auth_url"))!).url);
    expect(url.origin).toBe("https://claude.ai");
    child.stdin.write(`${url.searchParams.get("redirect_uri")}?code=code-1&state=${url.searchParams.get("state")}\n`);
    child.stdin.flush();
    for (let part = await reader.read(); !part.done; part = await reader.read()) output += new TextDecoder().decode(part.value);
    expect(await child.exited).toBe(0);
    expect(output).toContain('{"event":"done","account":"claude"}');
    expect(output).not.toMatch(/sk-ant-o|code-1/);
    expect(upstream.requests[0]?.json).toMatchObject({ grant_type: "authorization_code", code: "code-1" });

    const { stdout } = await runCommand(["catalog", "--provider", "claude", "--live"], settings);
    expect(JSON.parse(stdout).models).toMatchObject([{ id: `claude/${ID}`, price_in: null, chat: true }]);
    expect(upstream.requests.at(-1)?.headers.authorization).toBe("Bearer sk-ant-oat01-new");
  }, 20_000);
});

test("the browser sees Twinlex's page after a sign-in through pi-ai, without the token server's answer", async () => {
  upstream.reply = () => Response.json({ access_token: "sk-ant-oat01-new", refresh_token: "sk-ant-ort01-new", expires_in: 3600 });
  const signIn = async (query: (state: string) => string) => {
    const child = spawnGateway(["login", "claude"], settings);
    const reader = child.stdout.getReader();
    let output = "";
    while (!output.includes("paste_allowed")) output += new TextDecoder().decode((await reader.read()).value);
    const url = new URL(JSON.parse(output.split("\n").find((line) => line.includes("auth_url"))!).url);
    const response = await fetch(`${url.searchParams.get("redirect_uri")}?${query(url.searchParams.get("state")!)}`);
    const html = await response.text();
    child.stdin.end();
    await child.exited;
    return { status: response.status, html };
  };
  const done = await signIn((state) => `code=code-1&state=${state}`);
  const refused = await signIn(
    (state) => `error=access_denied&error_description=${encodeURIComponent('<b>no</b> {"token":1}')}&state=${state}`,
  );
  expect([done.status, refused.status]).toEqual([200, 400]);
  expect(done.html).toContain("Đăng nhập thành công");
  expect(refused.html).toContain("Chưa đăng nhập được");
  expect(refused.html).toContain("&lt;b&gt;no&lt;/b&gt;");
  expect(refused.html).not.toContain("token");
  const logo = readFileSync(path.resolve(import.meta.dir, "../../../apps/desktop/src-tauri/icons/128x128.png")).toString("base64");
  for (const { html } of [done, refused]) {
    expect(html).toContain(`data:image/png;base64,${logo}`);
    expect(html).not.toMatch(/<svg|Authentication|Signed in|You may/);
  }
}, 20_000);

describe("commands", () => {
  const lines = (stdout: string) =>
    stdout
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
  const DEVICE = { device_code: "dev-1", user_code: "AB-CD", verification_uri: "https://x.ai/device", expires_in: 600, interval: 1 };

  test("login shows the code and stores the tokens without printing them; accounts and logout follow", async () => {
    upstream.reply = (request) =>
      request.path === "/oauth2/device/code"
        ? Response.json(DEVICE)
        : Response.json({ access_token: "access-1", refresh_token: "refresh-1", expires_in: 3600 });
    const child = spawnGateway(["login", "supergrok"], settings);
    const stdout = await new Response(child.stdout).text();
    expect(await child.exited).toBe(0);
    expect(lines(stdout)).toEqual([
      { event: "device_code", user_code: "AB-CD", url: "https://x.ai/device", expires_in: 600 },
      { event: "done", account: "supergrok" },
    ]);
    expect(saved().credential).toMatchObject({ access: "access-1", refresh: "refresh-1" });

    const listed = await runCommand(["accounts"], settings);
    const expected = { id: "supergrok", label: "SuperGrok / X Premium", billing: "plan", signed_in: true, expired: false };
    expect(lines(listed.stdout)[0].accounts).toContainEqual(expected);
    expect(listed.stdout).not.toMatch(/access-1|refresh-1/);

    expect((await runCommand(["logout", "supergrok"], settings)).code).toBe(0);
    expect(saved()).toBeUndefined();
  }, 20_000);

  test("login ends when the app that started it goes away", async () => {
    upstream.reply = (request) =>
      request.path === "/oauth2/device/code" ? Response.json(DEVICE) : Response.json({ error: "authorization_pending" }, { status: 400 });
    const child = spawnGateway(["login", "supergrok"], settings);
    setTimeout(() => child.stdin.end(), 1500);
    const stdout = await new Response(child.stdout).text();
    expect(await child.exited).toBe(1);
    expect(lines(stdout).at(-1)).toMatchObject({ event: "error", code: "cancelled" });
  }, 20_000);

  test("the closed sign-ins are refused", async () => {
    for (const id of ["github-copilot", "openai-codex", "google-ai-ultra", "radius"]) {
      const { code, stdout } = await runCommand(["login", id], settings);
      expect(code).toBe(1);
      expect(lines(stdout)).toMatchObject([{ event: "error", code: "closed" }]);
    }
    expect(upstream.requests).toEqual([]);
    expect(existsSync(file)).toBe(false);
  });
});

describe("the token file", () => {
  test.skipIf(process.platform === "win32")("only its owner can read it", async () => {
    await store().modify("xai", async () => tokens(1));
    expect(statSync(file).mode & 0o777).toBe(0o600);
    expect(statSync(path.dirname(file)).mode & 0o777).toBe(0o700);
  });

  test("changes from many writers at once are all kept", async () => {
    const ids = Array.from({ length: 20 }, (_, i) => `p${i}`);
    await Promise.all(ids.map((id) => store().modify(id, async () => ({ type: "api_key", key: id }))));
    expect((await store().list()).map((c) => c.providerId).sort()).toEqual(ids.sort());
  }, 20_000);

  test("a failed change leaves the file as it was", async () => {
    await store().modify("xai", async () => tokens(1));
    const before = readFileSync(file, "utf8");
    const failing = store().modify("xai", () => Promise.reject(new Error("no network")));
    expect(await failing.catch((error: Error) => error.message)).toBe("no network");
    expect(readFileSync(file, "utf8")).toBe(before);
  });

  test("a damaged file is reported without its content and is not overwritten", async () => {
    await store().deviceId();
    writeFileSync(file, '{"access": "access-old", ');
    const { code, stdout } = await runCommand(["accounts"], settings);
    expect(code).toBe(1);
    expect(stdout).toContain("bị hỏng");
    expect(stdout).not.toContain("access-old");
    expect(readFileSync(file, "utf8")).toBe('{"access": "access-old", ');
  });
});
