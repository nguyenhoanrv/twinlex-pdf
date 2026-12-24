// `openai/…`, `gemini/…`, …: calls paid with an API key from the environment; and any model on a self-chosen server.
import type { Environment } from "../environment.ts";
import { GatewayError } from "../errors.ts";
import { apiKeyModels, type CallableModel, customModel, findModel } from "../models.ts";
import { type Billing, CLAUDE_PLAN_TOKEN, CUSTOM_PREFIX, providerByPrefix } from "../providers.ts";
import { callWithPi } from "./pi-call.ts";
import type { CallHooks, ChatAnswer, ChatRequest, ModelName, Route } from "./route.ts";

function missingKey(prefix: string): GatewayError {
  const entry = providerByPrefix(prefix);
  const sets = entry?.requiredSets.map((names) => names.join(" + ")).join(", hoặc ");
  return new GatewayError("auth", `thiếu key của ${entry?.label ?? prefix}: cần ${sets}`);
}

export function apiKeyRoute(env: Environment): Route {
  const models = apiKeyModels(env);
  const resolve = ({ prefix, id }: ModelName, baseUrl: string | undefined): CallableModel & { billing: Billing } => {
    if (prefix === CUSTOM_PREFIX) {
      if (baseUrl === undefined) throw new GatewayError("bad_request", "cần base_url của máy chủ tự chọn");
      return { ...customModel(id, baseUrl), billing: "api" };
    }
    const entry = providerByPrefix(prefix);
    if (!entry) throw new Error(`no provider for prefix ${prefix}`);
    return { ...findModel(entry, id), billing: entry.billing };
  };
  return {
    serves: (prefix) => prefix === CUSTOM_PREFIX || providerByPrefix(prefix) !== undefined,
    async call(name: ModelName, request: ChatRequest, hooks: CallHooks): Promise<ChatAnswer> {
      const target = resolve(name, request.baseUrl);
      const auth = await models.getAuth(target.model);
      if (!auth) throw missingKey(name.prefix);
      // pi-ai would call with the Claude plan behind such a token, and this route is for paid keys only.
      if (auth.auth.apiKey?.includes(CLAUDE_PLAN_TOKEN)) {
        throw new GatewayError("auth", "đây là token của gói Claude, không phải API key: hãy đăng nhập Claude và chọn model claude/…");
      }
      return callWithPi({ ...target, models, auth, env }, request, hooks);
    },
  };
}
