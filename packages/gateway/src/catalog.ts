// `catalog`: the providers and accounts a user can choose, and the models of one of them, from pi-ai's bundled list or (live) from the provider.
import type { AnyModel, Api, AuthResult, Model } from "@earendil-works/pi-ai";
import type { AccountsStore } from "./accounts-store.ts";
import { type Environment, secretsOf } from "./environment.ts";
import { classifyProviderFailure, GatewayError } from "./errors.ts";
import { apiKeyModels, builtinProvider, customModel, findModel, IDENTITY, unlistedModel } from "./models.ts";
import {
  ACCOUNTS,
  accountById,
  type Billing,
  CLAUDE_PLAN_TOKEN,
  CUSTOM_KEY_VAR,
  CUSTOM_PREFIX,
  type Field,
  type LiveList,
  PROVIDERS,
  type ProviderEntry,
  providerByPrefix,
} from "./providers.ts";
import { accountAuth, accountModels } from "./routes/account.ts";

const LIVE_TIMEOUT_MS = 10_000;
const MAX_LIVE_BYTES = 20_000_000;
const MAX_LIVE_MODELS = 5000;
/** Names of models that cannot translate text (a guess by name: the user can still type any model). */
const NOT_CHAT = /guard|computer-use|tts|audio|realtime|transcribe|embed|moderation|image/i;

export interface CatalogProvider {
  id: string;
  label: string;
  /** First part of this provider's model names. */
  prefix: string;
  auth: "api_key" | "account" | "none";
  billing: Billing;
  fields: readonly Field[];
  required_sets: readonly (readonly string[])[];
  needs_base_url: boolean;
  default_model: string | null;
  /** Whether `--live` works. */
  live: boolean;
}

export interface CatalogModel {
  id: string;
  name: string;
  /** US dollars per million tokens; null when unknown, and for plans. */
  price_in: number | null;
  price_out: number | null;
  max_input_tokens: number | null;
  /** null: the provider lists it, but whether it can chat is unknown. */
  chat: boolean | null;
}

export interface Catalog {
  providers: CatalogProvider[];
  provider: string | null;
  models: CatalogModel[] | null;
  source: "registry" | "live" | null;
}

/** The provider id used outside pi-ai: the prefix of the model names (`gemini`, not `google`), so settings saved before keep their meaning. */
function providersInfo(): CatalogProvider[] {
  const keyed = PROVIDERS.map(
    (p): CatalogProvider => ({
      ...{ id: p.prefix, label: p.label, prefix: p.prefix, auth: "api_key", billing: p.billing, fields: p.fields },
      ...{ required_sets: p.requiredSets, needs_base_url: false, default_model: p.defaultModel, live: p.live !== null },
    }),
  );
  const accounts = ACCOUNTS.map(
    (a): CatalogProvider => ({
      ...{ id: a.id, label: a.label, prefix: a.id, auth: "account", billing: a.billing, fields: [] },
      ...{ required_sets: [], needs_base_url: false, default_model: a.defaultModel, live: true },
    }),
  );
  const custom: CatalogProvider = {
    ...{ id: CUSTOM_PREFIX, label: "Khác (tương thích OpenAI)", prefix: CUSTOM_PREFIX, auth: "none", billing: "api" },
    fields: [{ name: CUSTOM_KEY_VAR, label: "API key", secret: true }],
    ...{ required_sets: [], needs_base_url: true, default_model: null, live: true },
  };
  return [...keyed, ...accounts, custom];
}

function modelItem(prefix: string, billing: Billing, model: Model<Api>, listed: boolean, priced: boolean): CatalogModel {
  const known = listed && priced && billing === "api";
  return {
    id: `${prefix}/${model.id}`,
    name: model.name,
    price_in: known ? model.cost.input : null,
    price_out: known ? model.cost.output : null,
    max_input_tokens: listed ? model.contextWindow : null,
    chat: NOT_CHAT.test(model.id) ? false : listed ? true : null,
  };
}

async function fetchJson(url: string, headers: Record<string, string>, secrets: string[], plan: boolean): Promise<unknown> {
  let response: Response;
  let text: string;
  try {
    const signal = AbortSignal.timeout(LIVE_TIMEOUT_MS);
    response = await fetch(url, { headers: { "user-agent": (IDENTITY.userAgent as { custom: string }).custom, ...headers }, signal });
    text = await response.text();
  } catch (error) {
    const reason = error instanceof Error && error.name === "TimeoutError" ? `quá ${LIVE_TIMEOUT_MS / 1000} giây` : "không kết nối được";
    throw new GatewayError("network", `không lấy được danh sách model: ${reason}`);
  }
  if (!response.ok) {
    const { status } = response;
    throw classifyProviderFailure({
      ...{ message: `${status}: ${text}`, plan, secrets },
      response: { status, headers: Object.fromEntries(response.headers) },
    });
  }
  if (text.length > MAX_LIVE_BYTES) throw new GatewayError("bad_request", "phản hồi danh sách model quá lớn");
  try {
    return JSON.parse(text);
  } catch {
    throw new GatewayError("bad_request", "phản hồi không phải danh sách model; base URL thường kết thúc bằng /v1");
  }
}

interface ListedName {
  id: string;
  name?: string;
}

/** The names in a model list: OpenAI's `{data: [{id}]}`, Together's bare array, ChatGPT's and Google's `{models: […]}`. */
function namesIn(body: unknown): ListedName[] {
  const lists = body as { data?: unknown; models?: unknown } | unknown[] | null;
  const items = Array.isArray(lists) ? lists : (lists?.data ?? lists?.models);
  if (!Array.isArray(items)) {
    throw new GatewayError(
      "bad_request",
      "phản hồi không phải danh sách model kiểu OpenAI ({data: [{id}]}); base URL thường kết thúc bằng /v1",
    );
  }
  return items.slice(0, MAX_LIVE_MODELS).flatMap((item: Record<string, unknown> | null): ListedName[] => {
    if (item?.visibility !== undefined && item.visibility !== "list") return []; // ChatGPT hides internal models this way
    const methods = item?.supportedGenerationMethods;
    if (Array.isArray(methods) && !methods.includes("generateContent")) return [];
    const id = item?.id ?? item?.slug ?? item?.name;
    const name = item?.display_name ?? item?.displayName;
    return typeof id === "string" && id ? [{ id: id.replace(/^models\//, ""), ...(typeof name === "string" && { name }) }] : [];
  });
}

function liveRequest(kind: LiveList, baseUrl: string, { auth }: AuthResult): { url: string; headers: Record<string, string> } {
  const key = auth.apiKey;
  const base = baseUrl.replace(/\/+$/, "");
  if (key?.includes(CLAUDE_PLAN_TOKEN)) {
    const headers = { authorization: `Bearer ${key}`, "anthropic-version": "2023-06-01", "anthropic-beta": "oauth-2025-04-20" };
    return { url: `${base}/v1/models?limit=1000`, headers };
  }
  if (kind === "anthropic")
    return { url: `${base}/v1/models?limit=1000`, headers: { "x-api-key": key ?? "", "anthropic-version": "2023-06-01" } };
  if (kind === "google") return { url: `${base}/models?pageSize=1000`, headers: { "x-goog-api-key": key ?? "" } };
  const own = Object.entries(auth.headers ?? {}).flatMap(([name, value]) => (value === null ? [] : [[name, value] as const]));
  // Mistral's base URL in pi-ai has no version part.
  const url = new URL(base).pathname === "/" && !/deepseek/.test(base) ? `${base}/v1/models` : `${base}/models`;
  return { url, headers: { ...(key && { authorization: `Bearer ${key}` }), ...Object.fromEntries(own) } };
}

async function liveModels(id: string, baseUrl: string | undefined, env: Environment, store: AccountsStore): Promise<CatalogModel[]> {
  if (id === CUSTOM_PREFIX) {
    if (!baseUrl) throw new GatewayError("bad_request", "cần base URL để lấy danh sách model");
    const { model } = customModel("x", baseUrl);
    const key = env[CUSTOM_KEY_VAR]?.trim();
    const { url, headers } = { url: `${model.baseUrl}/models`, headers: { ...(key && { authorization: `Bearer ${key}` }) } };
    const names = namesIn(await fetchJson(url, headers, secretsOf(env), false));
    return names.map((n) => modelItem(CUSTOM_PREFIX, "api", { ...model, id: n.id, name: n.name ?? n.id }, false, false));
  }
  const account = accountById(id);
  const entry = account ? PROVIDERS.find((p) => p.id === account.provider) : providerByPrefix(id);
  if (!entry) throw unknownProvider(id);
  if (!account && entry.live === null) throw new GatewayError("bad_request", `${entry.label} không có danh sách model để lấy trực tiếp`);
  const auth = account ? await accountAuth(accountModels(store), store, account) : await apiKeyModels(env).getAuth(entry.id);
  if (!auth) throw new GatewayError("auth", `thiếu key để lấy danh sách model của ${entry.label}`);
  const base = unlistedModel(entry, "x").baseUrl;
  const { url, headers } = liveRequest(entry.live, base, auth);
  const secrets = [...secretsOf(env), ...Object.values(headers).map((h) => h.replace(/^Bearer /, ""))];
  const billing = account?.billing ?? entry.billing;
  const names = namesIn(await fetchJson(url, headers, secrets, billing === "plan"));
  return names.map((n) => {
    const { model, listed, priced } = findModel(entry, n.id);
    return modelItem(account?.id ?? entry.prefix, billing, n.name ? { ...model, name: n.name } : model, listed, priced);
  });
}

function unknownProvider(id: string): GatewayError {
  return new GatewayError("bad_request", `không biết nhà cung cấp ${JSON.stringify(id)}`);
}

function registryModels(id: string): CatalogModel[] {
  if (id === CUSTOM_PREFIX) return [];
  const account = accountById(id);
  const entry: ProviderEntry | undefined = account ? PROVIDERS.find((p) => p.id === account.provider) : providerByPrefix(id);
  if (!entry) throw unknownProvider(id);
  const models: readonly AnyModel[] = builtinProvider(entry.id).getModels();
  return models
    .filter((m) => !NOT_CHAT.test(m.id))
    .map((m) => {
      const { model, listed, priced } = findModel(entry, m.id);
      return modelItem(account?.id ?? entry.prefix, account?.billing ?? entry.billing, model, listed, priced);
    });
}

export async function buildCatalog(
  options: { provider?: string; live?: boolean; baseUrl?: string },
  env: Environment,
  store: AccountsStore,
): Promise<Catalog> {
  const { provider, live, baseUrl } = options;
  if (provider === undefined) return { providers: providersInfo(), provider: null, models: null, source: null };
  const models = live ? await liveModels(provider, baseUrl, env, store) : registryModels(provider);
  return { providers: providersInfo(), provider, models, source: live ? "live" : "registry" };
}
