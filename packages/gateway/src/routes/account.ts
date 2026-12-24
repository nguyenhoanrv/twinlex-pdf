// `chatgpt/…`, `kimi-code/…`, …: calls made with an account the user signed in to, and the sign-in itself. The flows are pi-ai's.
import {
  type AuthEvent,
  type AuthPrompt,
  type Credential,
  createModels,
  ModelsError,
  type MutableModels,
  type OAuthAuth,
  type OAuthCredential,
} from "@earendil-works/pi-ai";
import { type AccountsStore, SignInExpiredError } from "../accounts-store.ts";
import type { Environment } from "../environment.ts";
import { GatewayError } from "../errors.ts";
import { APP_NAME, builtinProvider, findModel, IDENTITY } from "../models.ts";
import { ACCOUNTS, type AccountEntry, accountById, PROVIDERS } from "../providers.ts";
import { redactSignIn } from "../redact.ts";
import { callWithPi } from "./pi-call.ts";
import type { CallHooks, ChatAnswer, ChatRequest, ModelName, Route } from "./route.ts";

/** What providers answer when a refresh token is dead for good, or its client. Anything else (a timeout, a 5xx) may pass, so the tokens stay. */
const DEAD_TOKEN =
  /invalid_grant|invalid_client|invalid_refresh_token|refresh_token_(?:expired|invalidated|reused)|\btoken_expired\b|refresh unauthorized|session expired/i;

/** How a provider says, with a 403 or inside a stream, that the token of a call was taken back. Any other 403 can come from a firewall. */
const REVOKED_TOKEN = /\b(?:token|session|sign-in)\b[^.{}]{0,40}\b(?:revoked|invalidated|expired)\b/i;
/** pi-ai's provider id of the ChatGPT account. */
const CHATGPT = "openai";
/** The limit pi-ai has for its own refreshes. */
const REFRESH_TIMEOUT_MS = 15_000;

function withExpiry(oauth: OAuthAuth): OAuthAuth {
  return {
    ...oauth,
    async refresh(credential: OAuthCredential, signal: AbortSignal) {
      try {
        return await oauth.refresh(credential, signal);
      } catch (error) {
        // The provider's text is not kept: it can carry tokens.
        if (error instanceof Error && DEAD_TOKEN.test(error.message)) throw new SignInExpiredError("sign-in expired");
        throw error;
      }
    },
  };
}

function signInOf(providerId: string): OAuthAuth {
  const { oauth } = builtinProvider(providerId).auth;
  if (!oauth) throw new Error(`pi-ai has no sign-in for ${providerId}`);
  return withExpiry(oauth);
}

/** The providers behind the open accounts, with sign-in only: without an account they have no way to pay, not even with a key in the environment. */
export function accountModels(store: AccountsStore): MutableModels {
  const models = createModels({
    credentials: store,
    identity: IDENTITY,
    authContext: { env: async () => undefined, fileExists: async () => false },
  });
  for (const { provider: id } of ACCOUNTS) {
    const oauth = signInOf(id);
    if (id === CHATGPT) {
      // Loaded only for a sign-in: calls do not need it.
      oauth.login = async (interaction, options) => (await import("../chatgpt.ts")).signInWithChatGPT(store, interaction, options);
    }
    models.setProvider({ ...builtinProvider(id), auth: { oauth } });
  }
  return models;
}

/** Key and headers of a signed-in account, refreshed when they are about to run out. */
export async function accountAuth(models: MutableModels, store: AccountsStore, account: AccountEntry) {
  const signInAgain = () => new GatewayError("auth", `phiên đăng nhập ${account.label} đã hết hạn: hãy đăng nhập lại`);
  try {
    const auth = await models.getAuth(account.provider);
    if (auth) return auth;
  } catch (error) {
    if (!(error instanceof ModelsError)) throw error;
    if (error.cause instanceof SignInExpiredError) throw signInAgain();
    if (error.code === "oauth") throw new GatewayError("network", `chưa làm mới được phiên đăng nhập ${account.label}: hãy thử lại sau`);
    const reason = error.cause instanceof Error ? `: ${redactSignIn(error.cause.message)}` : "";
    throw new GatewayError("auth", `không đọc được tài khoản ${account.label}${reason}`);
  }
  if (await store.isExpired(account.provider)) throw signInAgain();
  throw new GatewayError("auth", `chưa đăng nhập ${account.label}`);
}

function refusesSignIn(error: unknown): error is GatewayError {
  return error instanceof GatewayError && error.code === "auth" && (error.upstreamStatus === 401 || REVOKED_TOKEN.test(error.message));
}

/**
 * Replaces the token a provider has just refused, although it has not run out. Does nothing when another call or process has replaced it, or
 * the user has signed out, meanwhile. False when the refresh failed for a reason that may pass: the tokens then stay.
 */
async function replaceToken(store: AccountsStore, providerId: string, used: Credential | undefined): Promise<boolean> {
  try {
    await store.modify(providerId, async (current) => {
      if (current?.type !== "oauth" || !isSame(current, used)) return undefined;
      return signInOf(providerId).refresh(current, AbortSignal.timeout(REFRESH_TIMEOUT_MS));
    });
    return true;
  } catch (error) {
    return error instanceof SignInExpiredError; // the store has marked the account
  }
}

/** The provider refuses even a fresh token: marks the account, so the settings screen offers to sign in again. */
async function endSignIn(store: AccountsStore, providerId: string, used: Credential | undefined): Promise<void> {
  const end = store.modify(providerId, async (current) => {
    if (isSame(current, used)) throw new SignInExpiredError("sign-in refused");
    return undefined;
  });
  await end.catch((error: unknown) => {
    if (!(error instanceof SignInExpiredError)) throw error;
  });
}

function isSame(current: Credential | undefined, used: Credential | undefined): boolean {
  return current?.type === "oauth" && used?.type === "oauth" && current.access === used.access;
}

/** Sign in with ChatGPT refuses `system` messages, which pi-ai sends to models without reasoning and so to every model it does not know. */
function withDeveloperRole(body: Record<string, unknown>): Record<string, unknown> {
  const input = (body.input as { role?: string }[]).map((item) => (item.role === "system" ? { ...item, role: "developer" } : item));
  return { ...body, input };
}

export function accountRoute(env: Environment, store: AccountsStore): Route {
  const models = accountModels(store);
  return {
    serves: (prefix) => accountById(prefix) !== undefined,
    async call({ prefix, id }: ModelName, request: ChatRequest, hooks: CallHooks): Promise<ChatAnswer> {
      const account = accountById(prefix);
      const entry = PROVIDERS.find((p) => p.id === account?.provider);
      if (!account || !entry) throw new Error(`no account for prefix ${prefix}`);
      const model = findModel(entry, id);
      // Sign in with ChatGPT refuses `top_p`. pi-ai leaves out the other fields it refuses, but passes this one on.
      const accepted = account.provider === CHATGPT ? { ...request, topP: undefined } : request;
      const chatgpt = account.provider === CHATGPT && { adjustBody: withDeveloperRole };
      let answering = false;
      const onText = (piece: string) => {
        answering = true;
        hooks.onText(piece);
      };
      for (let fresh = false; ; fresh = true) {
        const auth = await accountAuth(models, store, account);
        const used = await store.read(account.provider);
        try {
          return await callWithPi({ ...model, models, auth, billing: account.billing, env, ...chatgpt }, accepted, { ...hooks, onText });
        } catch (error) {
          if (!refusesSignIn(error)) throw error;
          if (fresh) {
            await endSignIn(store, account.provider, used);
            throw error;
          }
          if (!(await replaceToken(store, account.provider, used)) || answering) throw error;
        }
      }
    },
  };
}

export interface SignInHooks {
  signal: AbortSignal;
  notify(event: AuthEvent): void;
  /** Waits for the address the user copies from the browser when it cannot come back by itself. `signal` ends the wait. */
  pastedAddress(signal: AbortSignal): Promise<string>;
}

/**
 * Deletes the tokens and ends the session at the provider, where that is possible (ChatGPT). `null`: there was nothing to end or no way to;
 * false: the provider has not confirmed it.
 */
export async function signOut(account: AccountEntry, store: AccountsStore): Promise<boolean | null> {
  const credential = await store.take(account.provider);
  if (account.provider !== CHATGPT || credential?.type !== "oauth") return null;
  const { revokeChatGPT } = await import("../chatgpt.ts");
  return revokeChatGPT(credential);
}

/** Runs the sign-in and stores the tokens. One flow for all: browser with a local callback, code on the provider's page, or a pasted address. */
export async function signIn(account: AccountEntry, store: AccountsStore, hooks: SignInHooks): Promise<void> {
  const deviceId = await store.deviceId();
  const prompt = async (request: AuthPrompt): Promise<string> => {
    if (request.type === "manual_code") {
      return hooks.pastedAddress(request.signal ? AbortSignal.any([request.signal, hooks.signal]) : hooks.signal);
    }
    if (request.type === "select" && request.default !== undefined) return request.default;
    throw new Error(`sign-in asks for something the app cannot show: ${request.type}`);
  };
  await accountModels(store).login(
    account.provider,
    "oauth",
    { signal: hooks.signal, notify: hooks.notify, prompt },
    { getDeviceId: () => deviceId, agentName: APP_NAME },
  );
}
