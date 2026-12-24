// Sign in with ChatGPT as OpenAI documents it (developers.openai.com/siwc/token-sharing-open-source). pi-ai's own sign-in registers a new
// client every time and does not check the ID token, so this one takes its place; refreshing and calling stay pi-ai's.
import type { LoginOptions, OAuthCredential, ProviderAuthInteraction } from "@earendil-works/pi-ai";
import * as oidc from "openid-client";
import type { AccountsStore, Registration } from "./accounts-store.ts";
import { APP_NAME } from "./models.ts";
import { oauthErrorHtml, oauthSuccessHtml } from "./oauth-page.ts";

/** pi-ai's provider id, under which the account is stored. */
const CHATGPT_PROVIDER = "openai";

const ISSUER = new URL("https://auth.openai.com");
/** Stands for "not registered yet"; the callback then brings the client id OpenAI has issued. */
const NEW_CLIENT = "dynamic_agent_client";
const RESOURCE = "https://api.openai.com/v1";
const PLAN_SCOPE = "chatgpt.tokens.use.direct";
const SCOPE = `openid profile email offline_access resource.invoke ${PLAN_SCOPE}`;
/** The first sign-in has to use this port. Later ones may use another, but nothing else of the address may change. */
const CALLBACK_PORT = 1455;
const CALLBACK_PATH = "/auth/callback";
/** The access token counts as expired this long before it is, as in pi-ai's refresh. */
const EXPIRY_MARGIN_MS = 3 * 60 * 1000;
const REVOKE_ATTEMPTS = 3;
const REVOKE_TIMEOUT_S = 5;

/** `signal` ends every request of the configuration. */
async function configure(clientId: string, signal?: AbortSignal, timeoutS?: number): Promise<oidc.Configuration> {
  const customFetch: oidc.CustomFetch = (url, options) => {
    const signals = [options.signal, signal].filter((s) => s !== undefined && s !== null);
    return fetch(url, { ...(options as RequestInit), signal: AbortSignal.any(signals) });
  };
  const discovered = await oidc.discovery(ISSUER, clientId, undefined, oidc.None(), {
    [oidc.customFetch]: customFetch,
    ...(timeoutS !== undefined && { timeout: timeoutS }),
  });
  // OpenAI announces an `iss` parameter in the callback, but its documented callback has none. When it is there it is still checked.
  const { supportsPKCE: _, ...server } = discovered.serverMetadata();
  const config = new oidc.Configuration(
    { ...server, authorization_response_iss_parameter_supported: undefined },
    clientId,
    undefined,
    oidc.None(),
  );
  config[oidc.customFetch] = customFetch;
  if (timeoutS !== undefined) config.timeout = timeoutS;
  oidc.enableNonRepudiationChecks(config); // checks the ID token's signature against OpenAI's published keys
  return config;
}

interface Callback {
  redirectUri: string;
  /** The callback's address; only one that carries `state` counts. */
  address: Promise<URL>;
  /** Shows the browser how the sign-in went (`undefined`: well) and stops listening. */
  close(failure: Error | undefined): Promise<void>;
}

function listen(state: string, anyPort: boolean): Callback {
  const address = Promise.withResolvers<URL>();
  const outcome = Promise.withResolvers<Error | undefined>();
  const page = (html: string, status: number) =>
    new Response(html, { status, headers: { "content-type": "text/html; charset=utf-8", connection: "close" } });
  const serve = (port: number) =>
    Bun.serve({
      hostname: "127.0.0.1",
      port,
      idleTimeout: 120, // the browser waits while the tokens are fetched
      development: false,
      async fetch(request) {
        const url = new URL(request.url);
        if (url.pathname !== CALLBACK_PATH) return page(oauthErrorHtml("Callback route not found."), 404);
        // Any page in the browser can call this address; without the right state it must not end the sign-in.
        if (url.searchParams.get("state") !== state) return page(oauthErrorHtml("State mismatch."), 400);
        address.resolve(url);
        const failure = await outcome.promise;
        if (failure) return page(oauthErrorHtml("ChatGPT sign-in failed.", failure.message), 400);
        return page(oauthSuccessHtml("Signed in to ChatGPT. You may now close this page."), 200);
      },
    });
  let server: ReturnType<typeof serve>;
  try {
    server = serve(CALLBACK_PORT);
  } catch (error) {
    if (!anyPort || (error as NodeJS.ErrnoException).code !== "EADDRINUSE") throw error;
    server = serve(0);
  }
  return {
    redirectUri: `http://127.0.0.1:${server.port}${CALLBACK_PATH}`,
    address: address.promise,
    async close(failure) {
      outcome.resolve(failure);
      await Promise.race([server.stop(), Bun.sleep(500)]); // lets the browser have its page
      await server.stop(true);
    },
  };
}

function pastedCallback(input: string, redirectUri: string, state: string): URL {
  const url = URL.canParse(input) ? new URL(input) : undefined;
  if (!url || `${url.origin}${url.pathname}` !== redirectUri) throw new Error(`hãy dán nguyên địa chỉ bắt đầu bằng ${redirectUri}`);
  if (url.searchParams.get("state") !== state) throw new Error("địa chỉ này thuộc một lần đăng nhập khác");
  return url;
}

/** Why the sign-in failed, without the server's text: openid-client keeps whole responses in its errors. */
function describe(error: unknown): Error {
  if (error instanceof oidc.AuthorizationResponseError || error instanceof oidc.ResponseBodyError) {
    return new Error(
      error.error === "access_denied" ? "bạn chưa cho phép Twinlex dùng gói ChatGPT" : `OpenAI từ chối đăng nhập: ${error.error}`,
    );
  }
  if (error instanceof oidc.ClientError) return new Error(`phản hồi đăng nhập của OpenAI không hợp lệ (${error.code ?? "không rõ"})`);
  return error instanceof Error ? error : new Error(String(error));
}

/**
 * Signs in and returns the tokens. The client id that OpenAI issued to this user is used again at the next sign-in. It is put aside while a
 * sign-in runs and saved when it succeeds: if OpenAI no longer accepts it, or the user wants another ChatGPT account, the browser never comes
 * back with an answer, and the next attempt then registers anew instead of failing in the same way.
 */
export async function signInWithChatGPT(
  store: AccountsStore,
  { signal, notify, prompt }: ProviderAuthInteraction,
  options: LoginOptions | undefined,
): Promise<OAuthCredential> {
  const deviceId = options?.getDeviceId?.();
  if (!deviceId) throw new Error("Sign in with ChatGPT needs the id of this installation");
  const state = oidc.randomState();
  const nonce = oidc.randomNonce();
  const verifier = oidc.randomPKCECodeVerifier();
  const known = await store.registration(CHATGPT_PROVIDER);
  const callback = listen(state, known !== undefined);
  const pasteEnds = new AbortController();
  let failure: Error | undefined;
  try {
    const server = await configure(known?.client_id ?? NEW_CLIENT, signal);
    const url = oidc.buildAuthorizationUrl(server, {
      ...{ redirect_uri: callback.redirectUri, scope: SCOPE, resource: RESOURCE, state, nonce },
      ...{ code_challenge: await oidc.calculatePKCECodeChallenge(verifier), code_challenge_method: "S256" },
      ext_agent_host_id: `urn:uuid:${deviceId}`,
      ...(known ? known.email && { login_hint: known.email } : { agent_name_hint: options?.agentName ?? APP_NAME }),
    });
    await store.saveRegistration(CHATGPT_PROVIDER, undefined);
    notify({ type: "auth_url", url: url.href });
    const pasted = prompt({
      type: "manual_code",
      message: "Paste the address of the last page",
      placeholder: callback.redirectUri,
      signal: AbortSignal.any([pasteEnds.signal, signal]),
    }).then((input) => pastedCallback(input.trim(), callback.redirectUri, state));
    const address = await Promise.race([callback.address, pasted]);

    const issued = address.searchParams.get("client_id")?.trim();
    const clientId = known?.client_id ?? issued;
    // A refusal has no client id; the exchange below reports it.
    if (!clientId && !address.searchParams.has("error")) throw new Error("OpenAI không trả về mã ứng dụng");
    if (known && issued && issued !== known.client_id) throw otherAccount();
    notify({ type: "progress", message: "Đang nhận token của ChatGPT…" });
    const config = clientId && clientId !== known?.client_id ? await configure(clientId, signal) : server;
    const tokens = await oidc.authorizationCodeGrant(
      config,
      address,
      { expectedState: state, expectedNonce: nonce, pkceCodeVerifier: verifier, idTokenExpected: true },
      { resource: RESOURCE },
    );
    const claims = tokens.claims();
    if (!claims || !clientId) throw new Error("OpenAI không trả về danh tính của tài khoản");
    if (known && claims.sub !== known.sub) throw otherAccount();
    const scopes = tokens.scope?.split(" ") ?? [];
    if (!scopes.includes(PLAN_SCOPE)) throw new Error("bạn chưa cho phép Twinlex dùng gói ChatGPT");
    if (!tokens.refresh_token || !tokens.expires_in) throw new Error("phản hồi đăng nhập của OpenAI thiếu token");
    const registration: Registration = {
      ...{ client_id: clientId, sub: claims.sub },
      ...(typeof claims.email === "string" && { email: claims.email }),
    };
    await store.saveRegistration(CHATGPT_PROVIDER, registration);
    return {
      ...{ type: "oauth", access: tokens.access_token, refresh: tokens.refresh_token },
      ...{ expires: Date.now() + tokens.expires_in * 1000 - EXPIRY_MARGIN_MS, clientId, scopes },
    };
  } catch (error) {
    failure = describe(signal.aborted ? signal.reason : error);
    throw failure;
  } finally {
    pasteEnds.abort();
    await callback.close(failure);
  }
}

function otherAccount(): Error {
  return new Error("đây là một tài khoản ChatGPT khác lần trước: hãy bấm đăng nhập lần nữa để dùng tài khoản này");
}

/** Ends the session at OpenAI. False when that could not be confirmed; the tokens are gone from this machine either way. */
export async function revokeChatGPT({ refresh, clientId }: OAuthCredential): Promise<boolean> {
  if (typeof clientId !== "string") return false;
  for (let attempt = 1; ; attempt++) {
    try {
      const config = await configure(clientId, undefined, REVOKE_TIMEOUT_S);
      await oidc.tokenRevocation(config, refresh, { token_type_hint: "refresh_token" });
      return true;
    } catch (error) {
      const refusedForGood = error instanceof oidc.ResponseBodyError && error.status < 500;
      if (refusedForGood || attempt === REVOKE_ATTEMPTS) return false;
      await Bun.sleep(500 * attempt);
    }
  }
}
