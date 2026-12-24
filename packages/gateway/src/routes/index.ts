// All ways to reach a model, by the prefix of the model name. A new way is one more file and one more line in `createRoutes`.
import type { AccountsStore } from "../accounts-store.ts";
import type { Environment } from "../environment.ts";
import { GatewayError } from "../errors.ts";
import { customModelId, parseModelName } from "../models.ts";
import { CLOSED_PROVIDERS, CUSTOM_PREFIX, providerByPrefix } from "../providers.ts";
import { accountRoute } from "./account.ts";
import { apiKeyRoute } from "./api-key.ts";
import type { ModelName, Route } from "./route.ts";

export function createRoutes(env: Environment, store: AccountsStore): Route[] {
  return [apiKeyRoute(env), accountRoute(env, store)];
}

/**
 * The route for a model name. There is no fallback between routes: a name that asks for a plan never ends at a paid key. With a base URL the
 * call goes to that server and nowhere else.
 */
export function findRoute(routes: readonly Route[], name: string, baseUrl: string | undefined): { route: Route; model: ModelName } {
  let model = parseModelName(name);
  if (baseUrl !== undefined) {
    const ownRoute = routes.some((r) => r.serves(model.prefix)) && model.prefix !== CUSTOM_PREFIX && !providerByPrefix(model.prefix);
    if (ownRoute) throw new GatewayError("bad_request", `model ${name} không dùng được với base URL tự chọn`);
    model = { prefix: CUSTOM_PREFIX, id: customModelId(model, name) };
  }
  const route = routes.find((r) => r.serves(model.prefix));
  if (route) return { route, model };
  const closed = Object.hasOwn(CLOSED_PROVIDERS, model.prefix);
  throw new GatewayError(
    "bad_request",
    closed
      ? `Twinlex không mở nhà cung cấp ${JSON.stringify(model.prefix)}`
      : `không biết nhà cung cấp ${JSON.stringify(model.prefix)}: nếu nó có API kiểu OpenAI, hãy chọn "Khác" và nhập base URL`,
  );
}
