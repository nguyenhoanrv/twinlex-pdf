// Sign in with ChatGPT against a stand-in for OpenAI: registration and signing in again, the ID token, signing out, and calls on the plan.
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { AccountsStore } from "../src/accounts-store.ts";
import { builtinProvider } from "../src/models.ts";
import { type Gateway, runCommand, spawnGateway, startGateway } from "./support/gateway.ts";
import { failedResponse, responses } from "./support/replies.ts";
import { type Seen, startUpstream, type Upstream } from "./support/upstream.ts";

const AUTH = "https://auth.openai.com";
const PLAN_SCOPE = "chatgpt.tokens.use.direct";
const SCOPE = `openid profile email offline_access resource.invoke ${PLAN_SCOPE}`;
const MODEL = `chatgpt/${
  builtinProvider("openai")
    .getModels()
    .find((m) => m.id.startsWith("gpt-6"))!.id
}`;
/** What OpenAI's preview limitations name as refused, with the history field. */
const REFUSED_FIELDS = [
  ...["background", "conversation", "max_output_tokens", "max_tool_calls", "metadata", "moderation", "multi_agent", "prompt"],
  ...["prompt_cache_retention", "safety_identifier", "temperature", "top_logprobs", "top_p", "truncation", "user", "previous_response_id"],
];

const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const { privateKey: otherKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const base64url = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url");
function idToken(claims: object, key = privateKey): string {
  const now = Math.floor(Date.now() / 1000);
  const body = `${base64url({ alg: "RS256", kid: "k1", typ: "JWT" })}.${base64url({ iss: AUTH, iat: now, exp: now + 3600, ...claims })}`;
  return `${body}.${sign("sha256", Buffer.from(body), key).toString("base64url")}`;
}

let upstream: Upstream;
let dir: string;
let file: string;
let settings: Record<string, string>;
let gateways: Gateway[];

const store = () => new AccountsStore(file);
const saved = () => JSON.parse(readFileSync(file, "utf8"));
const form = (request: Seen) => Object.fromEntries(new URLSearchParams(request.body));
const to = (end: string) => upstream.requests.filter((r) => r.path.endsWith(end));
const start = async (more: Record<string, string> = {}) => {
  const gateway = await startGateway({ ...settings, ...more });
  gateways.push(gateway);
  return gateway;
};
const signedIn = (expires = Date.now() + 3_600_000) =>
  store().modify("openai", async () => ({ type: "oauth", access: "access-old", refresh: "refresh-old", expires, clientId: "oaiapp_1" }));
const REFRESHED = { access_token: "access-new", refresh_token: "refresh-new", expires_in: 3600, scope: SCOPE, id_token: "x.y.z" };

/** OpenAI's fixed answers; `token` and `rest` answer the token endpoint and everything else. */
function openAI(token: (request: Seen) => Response | Promise<Response>, rest: (request: Seen) => Response | Promise<Response>): void {
  upstream.reply = (request) => {
    if (request.path === "/.well-known/openid-configuration") {
      return Response.json({
        ...{ issuer: AUTH, authorization_endpoint: `${AUTH}/api/accounts/authorize`, token_endpoint: `${AUTH}/api/accounts/oauth/token` },
        ...{ revocation_endpoint: `${AUTH}/api/accounts/oauth/revoke`, jwks_uri: `${AUTH}/.well-known/jwks.json` },
        ...{ authorization_response_iss_parameter_supported: true, code_challenge_methods_supported: ["S256"] },
        ...{ id_token_signing_alg_values_supported: ["RS256"], response_types_supported: ["code"], subject_types_supported: ["public"] },
      });
    }
    if (request.path === "/.well-known/jwks.json") {
      return Response.json({ keys: [{ ...publicKey.export({ format: "jwk" }), kid: "k1", use: "sig", alg: "RS256" }] });
    }
    return request.path === "/api/accounts/oauth/token" ? token(request) : rest(request);
  };
}

interface SignIn {
  /** The page OpenAI shows, as the parameters it was opened with. */
  asked: Record<string, string>;
  page: { status: number; html: string };
  events: { event: string; code?: string; message?: string }[];
  output: string;
}

/** Signs in: the browser comes back with `callback`, and the token endpoint's ID token has `claims`. */
async function login(
  options: { callback?: Record<string, string>; claims?: object; key?: typeof privateKey; scope?: string; paste?: boolean } = {},
): Promise<SignIn> {
  let asked: Record<string, string> = {};
  openAI(
    (request) => {
      const { client_id: aud } = form(request);
      const id_token = idToken({ aud, sub: "user-1", email: "a@example.com", nonce: asked.nonce, ...options.claims }, options.key);
      const tokens = { access_token: "access-1", refresh_token: "refresh-1", token_type: "Bearer", expires_in: 3600 };
      return Response.json({ ...tokens, id_token, scope: options.scope ?? SCOPE });
    },
    () => new Response("unexpected", { status: 500 }),
  );
  const child = spawnGateway(["login", "chatgpt"], settings);
  const reader = child.stdout.getReader();
  let output = "";
  const read = async () => {
    const part = await reader.read();
    output += new TextDecoder().decode(part.value);
    return !part.done;
  };
  while (!output.includes("paste_allowed") && (await read()));
  const events = () =>
    output
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
  let page = { status: 0, html: "" };
  const opened = events().find((e) => e.event === "auth_url");
  if (opened) {
    asked = Object.fromEntries(new URL(opened.url).searchParams);
    const query = new URLSearchParams({ state: asked.state!, ...(options.callback ?? { code: "code-1", client_id: "oaiapp_1" }) });
    const address = `${asked.redirect_uri}?${query}`;
    if (options.paste) {
      child.stdin.write(`${address}\n`);
      child.stdin.flush();
    } else {
      expect((await fetch(`${asked.redirect_uri}?code=evil&state=guess`)).status).toBe(400); // does not end the sign-in
      const response = await fetch(address);
      page = { status: response.status, html: await response.text() };
    }
  }
  while (await read());
  await child.exited;
  return { asked, page, events: events(), output };
}
const outcome = ({ events }: SignIn) => events.at(-1);

beforeAll(() => {
  upstream = startUpstream();
});
afterAll(() => upstream?.stop());
beforeEach(() => {
  dir = mkdtempSync(path.join(os.tmpdir(), "twinlex-chatgpt-"));
  file = path.join(dir, "accounts.json");
  settings = { ...upstream.env, TWINLEX_ACCOUNTS_FILE: file };
  gateways = [];
  upstream.requests.length = 0;
});
afterEach(async () => {
  await Promise.all(gateways.map((g) => g.close()));
  rmSync(dir, { recursive: true, force: true });
});

describe("signing in", () => {
  test("the first time registers Twinlex and stores the tokens under the issued client id", async () => {
    const first = await login();
    expect(outcome(first)).toEqual({ event: "done", account: "chatgpt" } as never);
    expect(first.asked).toMatchObject({
      ...{ client_id: "dynamic_agent_client", agent_name_hint: "Twinlex PDF", response_type: "code", scope: SCOPE },
      ...{ redirect_uri: "http://127.0.0.1:1455/auth/callback", resource: "https://api.openai.com/v1", code_challenge_method: "S256" },
      ext_agent_host_id: `urn:uuid:${saved().device_id}`,
    });
    const sent = form(to("/oauth/token")[0]!);
    expect(sent).toMatchObject({
      ...{ grant_type: "authorization_code", client_id: "oaiapp_1", code: "code-1", resource: "https://api.openai.com/v1" },
      redirect_uri: first.asked.redirect_uri!,
    });
    expect(createHash("sha256").update(sent.code_verifier!).digest("base64url")).toBe(first.asked.code_challenge!);
    expect(saved().accounts.openai.credential).toMatchObject({ access: "access-1", refresh: "refresh-1", clientId: "oaiapp_1" });
    expect(saved().registrations.openai).toEqual({ client_id: "oaiapp_1", sub: "user-1", email: "a@example.com" });
    expect(first.page.status).toBe(200);
    expect(first.page.html).toContain("Đã kết nối tài khoản ChatGPT");
    expect(first.page.html).toContain("data:image/png;base64,");
    expect(first.output).not.toMatch(/access-1|refresh-1|code-1/);
  }, 20_000);

  test("again uses the same client id, also on another port, and works with a pasted address", async () => {
    await login();
    const busy = Bun.serve({ hostname: "127.0.0.1", port: 1455, fetch: () => new Response("another program") });
    try {
      const again = await login({ callback: { code: "code-2" }, paste: true });
      expect(outcome(again)?.event).toBe("done");
      expect(again.asked).toMatchObject({ client_id: "oaiapp_1", login_hint: "a@example.com" });
      expect(again.asked.agent_name_hint).toBeUndefined();
      expect(again.asked.redirect_uri).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/auth\/callback$/);
      expect(again.asked.redirect_uri).not.toContain(":1455/");
      expect(form(to("/oauth/token").at(-1)!)).toMatchObject({ client_id: "oaiapp_1", code: "code-2" });
    } finally {
      await busy.stop(true);
    }
  }, 20_000);

  test("the first time needs port 1455 and says when it is taken", async () => {
    const busy = Bun.serve({ hostname: "127.0.0.1", port: 1455, fetch: () => new Response("another program") });
    const taken = await login().finally(() => busy.stop(true));
    expect(outcome(taken)).toMatchObject({ event: "error", code: "port_busy" });
  }, 20_000);

  const invalid: [string, Parameters<typeof login>[0]][] = [
    ["an ID token signed with another key", { key: otherKey }],
    ["an ID token for another nonce", { claims: { nonce: "old" } }],
    ["an ID token for another client", { claims: { aud: "oaiapp_2" } }],
    ["an ID token of another issuer", { claims: { iss: "https://example.com" } }],
    ["an ID token that has run out", { claims: { iat: 1, exp: 2 } }],
    ["no permission to use the plan", { scope: "openid email" }],
    ["a callback without a client id", { callback: { code: "code-1" } }],
    ["a refusal by the user", { callback: { error: "access_denied" } }],
  ];
  test.each(invalid)(
    "%s ends the sign-in and stores nothing",
    async (_, options) => {
      const failed = await login(options);
      expect(outcome(failed)).toMatchObject({ event: "error", code: "failed" });
      expect(failed.page.status).toBe(400);
      expect(failed.page.html).toContain("Chưa đăng nhập được");
      expect(saved().accounts).toEqual({});
      expect(saved().registrations ?? {}).toEqual({});
      // A JWT up to its first dot: the random `state` in the address may hold the letters `eyJ` too.
      expect(failed.output + failed.page.html).not.toMatch(/access-1|refresh-1|eyJ[\w-]+\./);
    },
    20_000,
  );

  test("another ChatGPT account does not take over the client id; the next sign-in registers it, and the old tokens stay until then", async () => {
    await login();
    expect(outcome(await login({ callback: { code: "c" }, claims: { sub: "user-2" } }))).toMatchObject({ event: "error", code: "failed" });
    expect(saved().accounts.openai.credential.clientId).toBe("oaiapp_1");
    const next = await login({ callback: { code: "c", client_id: "oaiapp_2" }, claims: { sub: "user-2", email: "b@example.com" } });
    expect(next.asked.client_id).toBe("dynamic_agent_client");
    expect(saved().registrations.openai).toEqual({ client_id: "oaiapp_2", sub: "user-2", email: "b@example.com" });
  }, 30_000);
});

describe("signing out", () => {
  const REGISTERED = { client_id: "oaiapp_1", sub: "user-1", email: "a@example.com" };
  const signOut = async () => JSON.parse((await runCommand(["logout", "chatgpt"], settings)).stdout);
  const none = () => new Response("unexpected", { status: 500 });
  beforeEach(async () => {
    await signedIn();
    await store().saveRegistration("openai", REGISTERED);
  });

  test("ends the session at OpenAI, trying again when it is busy, and keeps the client id", async () => {
    openAI(none, () => new Response(null, { status: to("/oauth/revoke").length < 2 ? 503 : 200 }));
    expect(await signOut()).toEqual({ account: "chatgpt", signed_in: false, revoked: true });
    expect(to("/oauth/revoke").map(form)).toEqual(
      Array(2).fill({ token: "refresh-old", token_type_hint: "refresh_token", client_id: "oaiapp_1" }),
    );
    expect(saved().accounts).toEqual({});
    expect(saved().registrations.openai).toEqual({ client_id: "oaiapp_1", sub: "user-1" });
  }, 20_000);

  test("removes the tokens even when OpenAI does not confirm", async () => {
    openAI(none, none);
    expect(await signOut()).toEqual({ account: "chatgpt", signed_in: false, revoked: false });
    expect(readFileSync(file, "utf8")).not.toMatch(/refresh-old|access-old|@example/);
  }, 20_000);
});

describe("calls on the plan", () => {
  const API_KEY = { OPENAI_API_KEY: "sk-openai-key-1", TWINLEX_GATEWAY_ENV: "OPENAI_API_KEY" };
  const calls = () => to("/v1/responses");

  test("24 at once with an expired token refresh it once, with the issued client id", async () => {
    await signedIn(Date.now() - 1000);
    openAI(
      async () => {
        if (to("/oauth/token").length > 1) return Response.json({ error: "refresh_token_reused" }, { status: 400 });
        await Bun.sleep(300);
        return Response.json(REFRESHED);
      },
      () => responses(["xin ", "chào"]),
    );
    const gateway = await start(API_KEY);
    const answers = await Promise.all(Array.from({ length: 24 }, () => gateway.ask(MODEL)));
    expect(answers.map((a) => [a.status, a.body.choices[0]?.message.content])).toEqual(Array(24).fill([200, "xin chào"]));
    expect(answers[0]?.body.usage).toMatchObject({ cost: null, billing: "plan" });
    expect(to("/oauth/token").map(form)).toEqual([
      { grant_type: "refresh_token", client_id: "oaiapp_1", refresh_token: "refresh-old", resource: "https://api.openai.com/v1" },
    ]);
    expect(calls().length).toBe(24);
    expect(new Set(calls().map((r) => r.headers.authorization))).toEqual(new Set(["Bearer access-new"]));
    expect(new Set(upstream.requests.map((r) => r.host))).toEqual(new Set(["auth.openai.com", "api.openai.com"]));
    expect(saved().accounts.openai.credential).toMatchObject({ refresh: "refresh-new", clientId: "oaiapp_1" });
  });

  test.each([MODEL, "chatgpt/gpt-4o-mini", "chatgpt/gpt-not-in-the-catalog"])(
    "the request has no field OpenAI refuses: %s",
    async (model) => {
      await signedIn();
      openAI(
        () => new Response("unexpected", { status: 500 }),
        () => responses(["chào"]),
      );
      const { status } = await (await start()).ask(model, { temperature: 0.2, top_p: 0.9, max_tokens: 500 });
      expect(status).toBe(200);
      const { json } = calls()[0]!;
      expect(REFUSED_FIELDS.filter((field) => field in json)).toEqual([]);
      expect(json).toMatchObject({ store: false, stream: true });
      expect(Array.isArray(json.input)).toBe(true);
      expect(JSON.stringify(json.input)).not.toContain('"role":"system"');
      expect(JSON.stringify(json)).toContain("Dịch sang tiếng Việt.");
    },
  );

  const LIMIT = "subscription_sharing_usage_limit_exceeded";
  test.each([
    ["inside the stream", () => failedResponse(LIMIT, "limit"), "plan_limit"],
    ["as HTTP 429", () => Response.json({ error: { code: LIMIT, message: "limit" } }, { status: 429 }), "plan_limit"],
    ["when only the check is down", () => failedResponse("subscription_sharing_usage_unavailable", "later"), "network"],
    [
      "when the plan may not be used",
      () => Response.json({ error: { code: "subscription_sharing_user_not_eligible", message: "no" } }, { status: 403 }),
      "plan_limit",
    ],
    [
      "for a feature the plan lacks",
      () => Response.json({ error: { code: "subscription_sharing_unsupported_capability", message: "no" } }, { status: 400 }),
      "bad_request",
    ],
  ] as const)("a refusal %s is one call and no API key", async (_, reply, code) => {
    await signedIn();
    openAI(() => new Response("unexpected", { status: 500 }), reply);
    const { body } = await (await start(API_KEY)).ask(MODEL);
    expect(body.error?.code).toBe(code);
    expect(upstream.requests.map((r) => r.headers.authorization)).toEqual(["Bearer access-old"]);
    expect(saved().accounts.openai.credential.refresh).toBe("refresh-old");
  });

  test("a token OpenAI refuses, also when refreshed, signs the account out but keeps the client id", async () => {
    await signedIn();
    await store().saveRegistration("openai", { client_id: "oaiapp_1", sub: "user-1" });
    openAI(
      () => Response.json({ error: "invalid_grant" }, { status: 400 }),
      () => Response.json({ detail: "Invalid token" }, { status: 401 }),
    );
    const { status, body } = await (await start(API_KEY)).ask(MODEL);
    expect({ status, code: body.error?.code }).toEqual({ status: 401, code: "auth" });
    expect({ calls: calls().length, refreshes: to("/oauth/token").length }).toEqual({ calls: 1, refreshes: 1 });
    const { accounts } = JSON.parse((await runCommand(["accounts"], settings)).stdout);
    expect(accounts.find((a: { id: string }) => a.id === "chatgpt")).toMatchObject({ signed_in: false, expired: true });
    expect((await store().registration("openai"))?.client_id).toBe("oaiapp_1");
  });

  test("the model list is the account's own, in OpenAI's order, without hidden models", async () => {
    await signedIn();
    const models = [
      { slug: "gpt-new-sol", display_name: "GPT New", visibility: "list" },
      { slug: MODEL.slice("chatgpt/".length), display_name: "GPT Known", visibility: "list" },
      { slug: "internal", display_name: "Internal", visibility: "hide" },
    ];
    openAI(
      () => new Response("unexpected", { status: 500 }),
      () => Response.json({ models }),
    );
    const { stdout } = await runCommand(["catalog", "--provider", "chatgpt", "--live"], { ...settings, ...API_KEY });
    expect(JSON.parse(stdout).models.map((m: { id: string; name: string }) => [m.id, m.name])).toEqual([
      ["chatgpt/gpt-new-sol", "GPT New"],
      [MODEL, "GPT Known"],
    ]);
    expect(upstream.requests.map((r) => [r.host, r.path, r.headers.authorization])).toEqual([
      ["api.openai.com", "/v1/models", "Bearer access-old"],
    ]);
  });
});
