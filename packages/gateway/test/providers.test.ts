import { expect, test } from "bun:test";
import { builtinProviders } from "@earendil-works/pi-ai/providers/all";
import { findModel, unlistedModel } from "../src/models.ts";
import { ACCOUNTS, CLOSED_LOGINS, CLOSED_PROVIDERS, CUSTOM_PREFIX, PROVIDERS, providerByPrefix } from "../src/providers.ts";

const builtin = builtinProviders();
/** pi-ai has it, but only for an app that brings its own approved Google client. */
const NOT_BUILT_IN = ["google-ai-ultra"];

test("every pi-ai provider is either open or closed with a reason: decide about new ones in src/providers.ts", () => {
  const decided = [...PROVIDERS.map((p) => p.id), ...Object.keys(CLOSED_PROVIDERS)];
  expect(decided.sort()).toEqual([...builtin.map((p) => p.id), ...NOT_BUILT_IN].sort());
});

test("every pi-ai sign-in is either open or closed with a reason", () => {
  const signIns = builtin.filter((p) => p.auth.oauth).map((p) => p.id);
  const decided = [...ACCOUNTS.map((a) => a.provider), ...Object.keys(CLOSED_LOGINS)];
  expect(decided.sort()).toEqual([...signIns, ...NOT_BUILT_IN].sort());
});

test("no two providers or accounts share a model prefix", () => {
  const prefixes = [
    ...PROVIDERS.flatMap((p) => [...new Set([p.id, p.prefix, ...(p.aliases ?? [])])]),
    ...ACCOUNTS.map((a) => a.id),
    CUSTOM_PREFIX,
  ];
  expect(prefixes.length).toBe(new Set(prefixes).size);
});

test("each set of required variables is enough for pi-ai to find a key", async () => {
  for (const entry of PROVIDERS) {
    const apiKey = builtin.find((p) => p.id === entry.id)?.auth.apiKey;
    for (const names of entry.requiredSets) {
      const result = await apiKey?.resolve({
        ctx: { env: async (name) => (names.includes(name) ? "value" : undefined), fileExists: async () => true },
        signal: AbortSignal.timeout(5000),
      });
      expect(result, `${entry.id}: ${names.join(" + ")}`).toBeDefined();
    }
  }
});

test("default models are in pi-ai's catalog, with a price where calls are paid one by one", () => {
  for (const { defaultModel } of PROVIDERS) {
    if (defaultModel === null) continue;
    const slash = defaultModel.indexOf("/");
    const entry = providerByPrefix(defaultModel.slice(0, slash))!;
    const paid = entry.billing === "api" ? { priced: true } : {};
    expect(findModel(entry, defaultModel.slice(slash + 1)), defaultModel).toMatchObject({ listed: true, ...paid });
  }
});

test("an account's default model is in pi-ai's catalog, under the account's own prefix", () => {
  for (const { id, provider, defaultModel } of ACCOUNTS) {
    if (defaultModel === null) continue;
    expect(defaultModel.startsWith(`${id}/`), defaultModel).toBe(true);
    const entry = PROVIDERS.find((p) => p.id === provider)!;
    expect(findModel(entry, defaultModel.slice(id.length + 1)), defaultModel).toMatchObject({ listed: true });
  }
});

test("an unlisted model can be described for every open provider, without a price", () => {
  for (const entry of PROVIDERS) {
    const model = unlistedModel(entry, "some-new-model");
    expect(model.baseUrl !== undefined && model.api !== undefined, entry.id).toBe(true);
    expect(findModel(entry, "some-new-model")).toMatchObject({ listed: false, priced: false });
  }
});

test("an unlisted model takes no compat flag that only some of the provider's models have", () => {
  for (const entry of PROVIDERS) {
    const { api, compat } = unlistedModel(entry, "some-new-model");
    const peers = builtin
      .find((p) => p.id === entry.id)!
      .getModels()
      .filter((m) => m.api === api);
    for (const [flag, value] of Object.entries(compat ?? {})) {
      for (const peer of peers) expect((peer.compat as Record<string, unknown>)[flag], `${entry.id} ${peer.id} ${flag}`).toEqual(value);
    }
  }
});
