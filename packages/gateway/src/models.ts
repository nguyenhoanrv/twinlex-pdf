// pi-ai's providers and models as Twinlex uses them: how a model name maps to a provider, and how to call a model the catalog does not know.
import {
  type Api,
  type ClientIdentity,
  createModels,
  createProvider,
  getSupportedThinkingLevels,
  type Model,
  type MutableModels,
  type Provider,
  type ThinkingLevel,
} from "@earendil-works/pi-ai";
import { openAICompletionsApi } from "@earendil-works/pi-ai/api/openai-completions.lazy";
import { builtinProviders } from "@earendil-works/pi-ai/providers/all";
import packageJson from "../package.json" with { type: "json" };
import { type Environment, SORT_VAR } from "./environment.ts";
import { GatewayError } from "./errors.ts";
import { CUSTOM_KEY_VAR, CUSTOM_PREFIX, PROVIDERS, type ProviderEntry, providerByPrefix } from "./providers.ts";
import type { ModelName } from "./routes/route.ts";

export const APP_NAME = "Twinlex PDF";
/** Without it pi-ai introduces itself to every provider as `pi/<version>`. No attribution: that would add a link to every OpenRouter call. */
export const IDENTITY: ClientIdentity = { userAgent: { custom: `Twinlex/${packageJson.version}` }, attribution: null };

/** Sent as the key to a self-chosen server that needs none (Ollama, LM Studio). */
const NO_KEY = "no-key";
const PROVIDER_SORTS = ["throughput", "latency", "price"];
const FREE = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 };
/** An answer limit for unlisted models of the APIs that demand one: enough for any batch, and below what current models allow. */
const UNLISTED_MAX_TOKENS = 32_000;

/** A model ready for pi-ai, and what the gateway has to know besides. */
export interface CallableModel {
  model: Model<Api>;
  /** False for a model the catalog does not know: its limits are guesses and must not be sent. */
  listed: boolean;
  /** Whether the catalog's price can be trusted; without it the cost is unknown unless the provider reports it. */
  priced: boolean;
}

/** `gemini/x` → prefix `gemini`, id `x`. A name without a slash is OpenAI's, as before. */
export function parseModelName(name: string): ModelName {
  const slash = name.indexOf("/");
  const parsed = slash < 0 ? { prefix: "openai", id: name } : { prefix: name.slice(0, slash), id: name.slice(slash + 1) };
  if (!parsed.prefix || !parsed.id)
    throw new GatewayError("bad_request", `tên model ${JSON.stringify(name)} không hợp lệ: cần dạng nhà-cung-cấp/model`);
  return parsed;
}

/** The model name for a self-chosen server: a provider prefix is dropped once, anything else belongs to the server's own name. */
export function customModelId({ prefix, id }: ModelName, name: string): string {
  return prefix === CUSTOM_PREFIX || providerByPrefix(prefix) ? id : name;
}

let builtin: Map<string, Provider> | undefined;

export function builtinProvider(id: string): Provider {
  builtin ??= new Map(builtinProviders().map((p) => [p.id, p]));
  const provider = builtin.get(id);
  if (!provider) throw new Error(`pi-ai has no provider ${id}`);
  return provider;
}

function sameValue(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** The keys that every one of `objects` has with the same value; undefined when there is none. */
function commonPart<T extends object>(objects: readonly (T | undefined)[]): Partial<T> | undefined {
  const [first, ...rest] = objects;
  const shared = Object.entries(first ?? {}).filter(([key, value]) => rest.every((o) => sameValue(o?.[key as keyof T], value)));
  return shared.length > 0 ? (Object.fromEntries(shared) as Partial<T>) : undefined;
}

/**
 * A model the user typed that the catalog does not know. It gets only what holds for the whole provider: the API and base URL (from the
 * table when the provider's models differ), and the compat flags and headers that all its models on that API share. pi-ai derives the rest
 * from the provider and the URL. No single model's settings are copied: they describe that model.
 */
export function unlistedModel(entry: ProviderEntry, id: string): Model<Api> {
  const provider = builtinProvider(entry.id);
  const catalog = provider.getModels();
  const api = entry.unlisted?.api ?? catalog[0]?.api;
  const peers = catalog.filter((m) => m.api === api);
  const baseUrl = entry.unlisted?.baseUrl ?? peers[0]?.baseUrl;
  if (api === undefined || baseUrl === undefined) throw new Error(`no settings for unlisted models of ${entry.id}`);
  const headers = commonPart(peers.map((m) => m.headers));
  const compat = commonPart(peers.map((m) => m.compat as object | undefined));
  return {
    id,
    name: id,
    provider: entry.id,
    api,
    baseUrl,
    reasoning: false,
    input: ["text"],
    cost: FREE,
    contextWindow: 0, // unknown: pi-ai then does not shorten the answer to fit
    maxTokens: UNLISTED_MAX_TOKENS,
    ...(headers && { headers: headers as Record<string, string> }),
    ...(compat && { compat: compat as Model<Api>["compat"] }),
  };
}

/** Zero is a price only for models that say they are free; pi-ai also writes zero where it knows none. */
function hasPrice({ id, cost }: Model<Api>): boolean {
  return cost.input > 0 || cost.output > 0 || /free\b/i.test(id);
}

export function findModel(entry: ProviderEntry, id: string): CallableModel {
  const found = builtinProvider(entry.id)
    .getModels()
    .find((m) => m.id === id);
  if (!found) return { model: unlistedModel(entry, id), listed: false, priced: false };
  const priced = hasPrice(found);
  if (entry.id !== "openrouter" || found.api === "openai-completions") return { model: found, listed: true, priced };
  // OpenRouter's Claude models are listed on its Anthropic-style API, which needs an answer limit in every request (OpenRouter reserves
  // credit for all of it) and takes no provider sort from pi-ai. They answer on the common API too.
  const { api, baseUrl, compat } = unlistedModel(entry, id);
  return { model: { ...found, api, baseUrl, compat }, listed: true, priced };
}

/** OpenRouter serves a model from several hosts at very different speeds; the sort picks among them. "default" or empty leaves it to OpenRouter. */
export function withProviderSort(model: Model<Api>, env: Environment): Model<Api> {
  if (model.provider !== "openrouter") return model;
  const sort = (env[SORT_VAR] ?? "throughput").trim().toLowerCase();
  if (sort === "" || sort === "default") return model;
  if (!PROVIDER_SORTS.includes(sort)) {
    throw new GatewayError(
      "bad_request",
      `${SORT_VAR}=${JSON.stringify(sort)} không hợp lệ: dùng ${PROVIDER_SORTS.join(", ")} hoặc default`,
    );
  }
  return { ...model, compat: { ...model.compat, openRouterRouting: { sort } } as Model<Api>["compat"] };
}

/** The lowest level the model allows; undefined switches reasoning off. Translating gains nothing from long reasoning. */
export function lowestReasoning(model: Model<Api>): ThinkingLevel | undefined {
  const level = getSupportedThinkingLevels(model)[0];
  return level === undefined || level === "off" ? undefined : level;
}

/** All open providers with API keys only: a provider's sign-in is taken out, so a key route cannot reach an account. */
export function apiKeyModels(env: Environment): MutableModels {
  const models = createModels({
    identity: IDENTITY,
    authContext: {
      env: async (name) => env[name]?.trim() || undefined,
      fileExists: async (path) => await Bun.file(path.replace(/^~(?=\/|$)/, env.HOME ?? env.USERPROFILE ?? "~")).exists(),
    },
  });
  for (const entry of PROVIDERS) {
    const provider = builtinProvider(entry.id);
    models.setProvider({ ...provider, auth: { apiKey: provider.auth.apiKey } });
  }
  models.setProvider(
    createProvider({
      id: CUSTOM_PREFIX,
      auth: {
        apiKey: { name: CUSTOM_KEY_VAR, resolve: async () => ({ auth: { apiKey: env[CUSTOM_KEY_VAR]?.trim() || NO_KEY } }) },
      },
      models: [],
      api: openAICompletionsApi(),
    }),
  );
  return models;
}

/** A model on a self-chosen OpenAI-compatible server. */
export function customModel(id: string, baseUrl: string): CallableModel {
  const url = URL.canParse(baseUrl) ? new URL(baseUrl) : undefined;
  if (url?.protocol !== "http:" && url?.protocol !== "https:") {
    throw new GatewayError("bad_request", "base URL không hợp lệ: cần địa chỉ http:// hoặc https://, thường kết thúc bằng /v1");
  }
  // Small servers know the old field names only; OpenAI's own API rejects the old name for its newer models.
  const compat = url.hostname === "api.openai.com" ? {} : { supportsStore: false, maxTokensField: "max_tokens" as const };
  const model: Model<"openai-completions"> = {
    id,
    name: id,
    provider: CUSTOM_PREFIX,
    api: "openai-completions",
    baseUrl: baseUrl.replace(/\/+$/, ""),
    reasoning: false,
    input: ["text"],
    cost: FREE,
    contextWindow: 0,
    maxTokens: UNLISTED_MAX_TOKENS,
    compat,
  };
  return { model, listed: false, priced: false };
}
