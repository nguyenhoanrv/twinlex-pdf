// The provider table: which of pi-ai's providers Twinlex offers, under which model prefix, and which variables configure them.
// It does not import pi-ai, so environment.ts can use it before pi-ai loads. test/providers.test.ts compares it with pi-ai: a provider
// that pi-ai adds, removes or configures differently fails there, and a person decides whether to open it.

/** `plan`: calls use up a subscription, so a call has no price of its own. */
export type Billing = "api" | "plan";

export interface Field {
  /** Environment variable that carries the value. */
  name: string;
  label: string;
  secret: boolean;
}

/** The form of the provider's own model list; null when it has none the gateway can read. */
export type LiveList = "openai" | "anthropic" | "google" | null;

export interface ProviderEntry {
  /** pi-ai's provider id. */
  id: string;
  /** First part of the model names. The app has stored names with these prefixes since before the gateway, so they never change. */
  prefix: string;
  /** Other spellings accepted on input, for names written in older configuration files. The pi-ai id is always accepted. */
  aliases?: readonly string[];
  label: string;
  billing: Billing;
  fields: readonly Field[];
  /** Sets of variables; the provider is configured when every variable of any one set has a value. */
  requiredSets: readonly (readonly string[])[];
  defaultModel: string | null;
  live: LiveList;
  /** Only for providers whose models do not share one API and base URL: how to call a model the catalog does not know. */
  unlisted?: { api: string; baseUrl?: string };
}

const secret = (name: string, label = "API key"): Field => ({ name, label, secret: true });
const plain = (name: string, label: string): Field => ({ name, label, secret: false });

function keyed(
  id: string,
  label: string,
  keyVar: string,
  more: Partial<Pick<ProviderEntry, "prefix" | "aliases" | "billing" | "defaultModel" | "live" | "unlisted">> = {},
): ProviderEntry {
  return {
    id,
    prefix: id,
    label,
    billing: "api",
    fields: [secret(keyVar)],
    requiredSets: [[keyVar]],
    defaultModel: null,
    live: "openai",
    ...more,
  };
}

const COMPLETIONS = { api: "openai-completions" };
const PLAN = { billing: "plan" } as const;

/** In the order the app shows them: the seven providers it had before come first. */
export const PROVIDERS: readonly ProviderEntry[] = [
  keyed("openrouter", "OpenRouter", "OPENROUTER_API_KEY", { defaultModel: "openrouter/deepseek/deepseek-chat", unlisted: COMPLETIONS }),
  keyed("openai", "OpenAI", "OPENAI_API_KEY", { defaultModel: "openai/gpt-4o-mini" }),
  keyed("anthropic", "Anthropic", "ANTHROPIC_API_KEY", { defaultModel: "anthropic/claude-haiku-4-5", live: "anthropic" }),
  keyed("google", "Google Gemini", "GEMINI_API_KEY", { prefix: "gemini", defaultModel: "gemini/gemini-2.5-flash", live: "google" }),
  keyed("deepseek", "DeepSeek", "DEEPSEEK_API_KEY", { defaultModel: "deepseek/deepseek-flash" }),
  keyed("groq", "Groq", "GROQ_API_KEY", { defaultModel: "groq/openai/gpt-oss-20b" }),
  keyed("mistral", "Mistral", "MISTRAL_API_KEY", { defaultModel: "mistral/mistral-small-latest" }),
  {
    id: "amazon-bedrock",
    prefix: "amazon-bedrock",
    aliases: ["bedrock"],
    label: "Amazon Bedrock",
    billing: "api",
    fields: [
      secret("AWS_BEARER_TOKEN_BEDROCK", "Bedrock API key"),
      secret("AWS_ACCESS_KEY_ID", "Access key ID"),
      secret("AWS_SECRET_ACCESS_KEY", "Secret access key"),
      secret("AWS_SESSION_TOKEN", "Session token"),
      plain("AWS_PROFILE", "AWS profile"),
      plain("AWS_REGION", "Region"),
    ],
    requiredSets: [["AWS_BEARER_TOKEN_BEDROCK"], ["AWS_PROFILE"], ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"]],
    defaultModel: null,
    live: null,
    unlisted: { api: "bedrock-converse-stream", baseUrl: "https://bedrock-runtime.us-east-1.amazonaws.com" },
  },
  keyed("ant-ling", "Ant Ling", "ANT_LING_API_KEY"),
  {
    id: "azure",
    prefix: "azure",
    label: "Azure OpenAI",
    billing: "api",
    fields: [
      secret("AZURE_OPENAI_API_KEY"),
      plain("AZURE_OPENAI_RESOURCE_NAME", "Resource name"),
      plain("AZURE_OPENAI_BASE_URL", "Base URL"),
      plain("AZURE_OPENAI_API_VERSION", "API version"),
      plain("AZURE_OPENAI_DEPLOYMENT_NAME_MAP", "Deployment names (model=deployment, …)"),
    ],
    requiredSets: [
      ["AZURE_OPENAI_API_KEY", "AZURE_OPENAI_RESOURCE_NAME"],
      ["AZURE_OPENAI_API_KEY", "AZURE_OPENAI_BASE_URL"],
    ],
    defaultModel: null,
    live: null,
    unlisted: { api: "azure-openai-responses" },
  },
  keyed("baseten", "Baseten", "BASETEN_API_KEY"),
  keyed("cerebras", "Cerebras", "CEREBRAS_API_KEY"),
  {
    id: "cloudflare-ai-gateway",
    prefix: "cloudflare-ai-gateway",
    label: "Cloudflare AI Gateway",
    billing: "api",
    fields: [secret("CLOUDFLARE_API_KEY"), plain("CLOUDFLARE_ACCOUNT_ID", "Account ID"), plain("CLOUDFLARE_GATEWAY_ID", "Gateway ID")],
    requiredSets: [["CLOUDFLARE_API_KEY", "CLOUDFLARE_ACCOUNT_ID", "CLOUDFLARE_GATEWAY_ID"]],
    defaultModel: null,
    live: null,
    unlisted: COMPLETIONS,
  },
  {
    id: "cloudflare-workers-ai",
    prefix: "cloudflare-workers-ai",
    aliases: ["cloudflare"],
    label: "Cloudflare Workers AI",
    billing: "api",
    fields: [secret("CLOUDFLARE_API_KEY"), plain("CLOUDFLARE_ACCOUNT_ID", "Account ID")],
    requiredSets: [["CLOUDFLARE_API_KEY", "CLOUDFLARE_ACCOUNT_ID"]],
    defaultModel: null,
    live: null,
  },
  keyed("fireworks", "Fireworks", "FIREWORKS_API_KEY", { aliases: ["fireworks_ai"], unlisted: COMPLETIONS }),
  {
    id: "google-vertex",
    prefix: "google-vertex",
    aliases: ["vertex_ai"],
    label: "Google Vertex AI",
    billing: "api",
    fields: [
      secret("GOOGLE_CLOUD_API_KEY"),
      plain("GOOGLE_CLOUD_PROJECT", "Project ID"),
      plain("GOOGLE_CLOUD_LOCATION", "Location"),
      plain("GOOGLE_APPLICATION_CREDENTIALS", "Credentials file"),
    ],
    requiredSets: [["GOOGLE_CLOUD_API_KEY"], ["GOOGLE_CLOUD_PROJECT", "GOOGLE_CLOUD_LOCATION"]],
    defaultModel: null,
    live: null,
  },
  keyed("huggingface", "Hugging Face", "HF_TOKEN"),
  keyed("kimi-coding", "Kimi For Coding", "KIMI_API_KEY", { ...PLAN, defaultModel: "kimi-coding/kimi-for-coding" }),
  keyed("meta", "Meta", "META_API_KEY"),
  keyed("minimax", "MiniMax", "MINIMAX_API_KEY", { live: null }),
  keyed("minimax-cn", "MiniMax (Trung Quốc)", "MINIMAX_CN_API_KEY", { live: null }),
  keyed("moonshotai", "Moonshot AI", "MOONSHOT_API_KEY", { aliases: ["moonshot"] }),
  keyed("moonshotai-cn", "Moonshot AI (Trung Quốc)", "MOONSHOT_API_KEY"),
  keyed("nvidia", "NVIDIA", "NVIDIA_API_KEY", { aliases: ["nvidia_nim"] }),
  keyed("opencode", "OpenCode Zen", "OPENCODE_API_KEY", { unlisted: COMPLETIONS }),
  keyed("opencode-go", "OpenCode Go", "OPENCODE_API_KEY", {
    ...PLAN,
    defaultModel: "opencode-go/deepseek-v4.1-flash",
    unlisted: COMPLETIONS,
  }),
  keyed("qwen-token-plan", "Qwen Token Plan Team", "QWEN_TOKEN_PLAN_TEAM_API_KEY", {
    ...PLAN,
    defaultModel: "qwen-token-plan/qwen3.8-flash",
  }),
  keyed("qwen-token-plan-cn", "Qwen Token Plan Team (Trung Quốc)", "QWEN_TOKEN_PLAN_TEAM_CN_API_KEY", {
    ...PLAN,
    defaultModel: "qwen-token-plan-cn/qwen3.8-flash",
  }),
  keyed("qwen-token-plan-individual", "Qwen Token Plan Individual", "QWEN_TOKEN_PLAN_INDIVIDUAL_API_KEY", {
    ...PLAN,
    defaultModel: "qwen-token-plan-individual/qwen3.8-flash",
  }),
  keyed("qwen-token-plan-individual-cn", "Qwen Token Plan Individual (Trung Quốc)", "QWEN_TOKEN_PLAN_INDIVIDUAL_CN_API_KEY", {
    ...PLAN,
    defaultModel: "qwen-token-plan-individual-cn/qwen3.8-flash",
  }),
  keyed("together", "Together AI", "TOGETHER_API_KEY", { aliases: ["together_ai"] }),
  keyed("vercel-ai-gateway", "Vercel AI Gateway", "AI_GATEWAY_API_KEY", { aliases: ["vercel_ai_gateway"], live: null }),
  keyed("xai", "xAI", "XAI_API_KEY"),
  keyed("xiaomi", "Xiaomi", "XIAOMI_API_KEY", { aliases: ["xiaomi_mimo"] }),
  keyed("xiaomi-token-plan-ams", "Xiaomi Token Plan (châu Âu)", "XIAOMI_TOKEN_PLAN_AMS_API_KEY", {
    ...PLAN,
    defaultModel: "xiaomi-token-plan-ams/mimo-v2.6-flash",
  }),
  keyed("xiaomi-token-plan-cn", "Xiaomi Token Plan (Trung Quốc)", "XIAOMI_TOKEN_PLAN_CN_API_KEY", {
    ...PLAN,
    defaultModel: "xiaomi-token-plan-cn/mimo-v2.6-flash",
  }),
  keyed("xiaomi-token-plan-sgp", "Xiaomi Token Plan (Singapore)", "XIAOMI_TOKEN_PLAN_SGP_API_KEY", {
    ...PLAN,
    defaultModel: "xiaomi-token-plan-sgp/mimo-v2.6-flash",
  }),
  keyed("zai", "Z.AI (GLM Coding Plan)", "ZAI_API_KEY", { ...PLAN, defaultModel: "zai/glm-5.3-flash" }),
  keyed("zai-coding-cn", "Z.AI (GLM Coding Plan, Trung Quốc)", "ZAI_CODING_CN_API_KEY", {
    ...PLAN,
    defaultModel: "zai-coding-cn/glm-5.3-flash",
  }),
];

const COPILOT = "pi-ai signs in and calls as VS Code's own client; Copilot needs GitHub's official SDK instead";
const CODEX = "replaced by Sign in with ChatGPT, the route OpenAI documents for other apps";
const ULTRA = "needs a Google client that Google has approved for Twinlex";
const RADIUS = "Pi's own service";

/** pi-ai providers that are not offered at all, with the reason. google-ai-ultra is not among pi-ai's built-in ones: it needs that client. */
export const CLOSED_PROVIDERS: Readonly<Record<string, string>> = {
  "github-copilot": COPILOT,
  "openai-codex": CODEX,
  "google-ai-ultra": ULTRA,
  radius: RADIUS,
  typesafe: "has only classifier models, none that can chat",
};

/** A sign-in that pi-ai implements. Its models have their own prefix, so an account never stands in for an API key or the reverse. */
export interface AccountEntry {
  /** Name on the command line and first part of the model names. */
  id: string;
  /** pi-ai's provider id. */
  provider: string;
  label: string;
  billing: Billing;
  /** Suggested for translation, a small fast model. Null when the account's own list decides. */
  defaultModel: string | null;
}

export const ACCOUNTS: readonly AccountEntry[] = [
  // pi-ai signs in with Claude Code's client id and calls with its headers, as Pi Roam does. Anthropic does not allow other apps to do so and
  // may block the account. The app shows no warning about it (owner decision, 2026-12-24); docs/reader-app.md says so.
  { id: "claude", provider: "anthropic", label: "Claude", billing: "plan", defaultModel: "claude/claude-haiku-5-5" },
  { id: "chatgpt", provider: "openai", label: "ChatGPT", billing: "plan", defaultModel: null },
  // OpenRouter's sign-in returns a permanent API key that is paid per use, not a plan.
  {
    id: "openrouter-account",
    provider: "openrouter",
    label: "OpenRouter",
    billing: "api",
    defaultModel: "openrouter-account/deepseek/deepseek-chat",
  },
  { id: "kimi-code", provider: "kimi-coding", label: "Kimi Code", billing: "plan", defaultModel: "kimi-code/kimi-for-coding" },
  { id: "meta-muse", provider: "meta", label: "Meta Muse", billing: "plan", defaultModel: "meta-muse/muse-ember-1.1" },
  { id: "supergrok", provider: "xai", label: "SuperGrok / X Premium", billing: "plan", defaultModel: "supergrok/grok-4.3" },
];

/** Part of every token of a Claude account, and of no API key; pi-ai tells the two apart by it. */
export const CLAUDE_PLAN_TOKEN = "sk-ant-oat";

/** Sign-ins pi-ai has that Twinlex refuses, with the reason. */
export const CLOSED_LOGINS: Readonly<Record<string, string>> = {
  "github-copilot": COPILOT,
  "openai-codex": CODEX,
  "google-ai-ultra": ULTRA,
  radius: RADIUS,
};

/** The self-chosen OpenAI-compatible server ("Khác" in the app). Its key is never another provider's key. */
export const CUSTOM_PREFIX = "other";
export const CUSTOM_KEY_VAR = "TWINLEX_CUSTOM_API_KEY";

export function providerByPrefix(prefix: string): ProviderEntry | undefined {
  return PROVIDERS.find((p) => p.prefix === prefix || p.id === prefix || p.aliases?.includes(prefix));
}

export function accountById(id: string): AccountEntry | undefined {
  return ACCOUNTS.find((a) => a.id === id);
}
