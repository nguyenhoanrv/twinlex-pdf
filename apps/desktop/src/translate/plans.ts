// Subscriptions that can pay for a translation, by model prefix: the name to show, where to see what is left, where to get the plan's own key.
// Which prefixes are plans is decided by the gateway (`billing` in its provider table); plans.test.ts fails when this table misses one. It is
// kept here because results and the run log have to name the plan without loading the catalog.

interface Plan {
  name: string;
  /** Page where the user sees how much of the plan is used. */
  usageUrl?: string;
  /** Page that gives the plan's own key (plans without a sign-in): the provider's ordinary, paid-per-use key does not use the plan. */
  keyUrl?: string;
}

const XIAOMI_KEYS = "https://platform.xiaomimimo.com/#/console/plan-manage";

export const PLANS: Readonly<Record<string, Plan>> = {
  claude: { name: "Claude", usageUrl: "https://claude.ai/new#settings/usage" },
  // this page also manages which apps may use the plan (developers.openai.com/siwc/ui-ux-guidelines)
  chatgpt: { name: "ChatGPT", usageUrl: "https://chatgpt.com/settings/usage" },
  "kimi-code": { name: "Kimi Code" },
  "meta-muse": { name: "Meta Muse" },
  supergrok: { name: "SuperGrok / X Premium" },
  "kimi-coding": { name: "Kimi For Coding", keyUrl: "https://www.kimi.com/help/kimi-code/membership-guide" },
  "opencode-go": { name: "OpenCode Go", keyUrl: "https://opencode.ai/console/api#personal-api-keys" },
  "qwen-token-plan": { name: "Qwen Token Plan", keyUrl: "https://www.alibabacloud.com/help/en/model-studio/token-plan-team-quickstart" },
  "qwen-token-plan-cn": { name: "Qwen Token Plan", keyUrl: "https://help.aliyun.com/en/model-studio/token-plan-team-quickstart" },
  "qwen-token-plan-individual": {
    name: "Qwen Token Plan",
    keyUrl: "https://www.alibabacloud.com/help/en/model-studio/token-plan-personal-overview",
  },
  "qwen-token-plan-individual-cn": {
    name: "Qwen Token Plan",
    keyUrl: "https://help.aliyun.com/en/model-studio/token-plan-personal-overview",
  },
  "xiaomi-token-plan-ams": { name: "Xiaomi Token Plan", keyUrl: XIAOMI_KEYS },
  "xiaomi-token-plan-cn": { name: "Xiaomi Token Plan", keyUrl: XIAOMI_KEYS },
  "xiaomi-token-plan-sgp": { name: "Xiaomi Token Plan", keyUrl: XIAOMI_KEYS },
  zai: { name: "GLM Coding Plan", keyUrl: "https://z.ai/manage-apikey/apikey-list" },
  "zai-coding-cn": { name: "GLM Coding Plan", keyUrl: "https://bigmodel.cn/coding-plan/personal/overview" },
};

/** The plan that pays for `model`; null when it is paid per use (or no model is known). */
export function planOf(model: string | null | undefined): Plan | null {
  const slash = model?.indexOf("/") ?? -1;
  const prefix = slash > 0 ? model!.slice(0, slash) : "";
  return Object.entries(PLANS).find(([p]) => p === prefix)?.[1] ?? null;
}

/** Name of the account `model` is signed in with; null when it is called with a key. */
export function accountNameOf(model: string | null | undefined): string | null {
  if (model?.startsWith("openrouter-account/")) return "OpenRouter"; // a sign-in, but paid per use
  const plan = planOf(model);
  return plan && !plan.keyUrl ? plan.name : null;
}

/** "gói Claude"; "gói đang có" when the run was paid by a plan this app has no name for. */
export const planText = (model: string | null | undefined): string => {
  const plan = planOf(model);
  return plan ? `gói ${plan.name}` : "gói đang có";
};
