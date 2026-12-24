import type { ProviderInfo } from "@twinlex/contracts/model-catalog";

/** A catalog entry with one required key named after its id, unless overridden. */
export function fakeProvider(over: Partial<ProviderInfo> & Pick<ProviderInfo, "id" | "label">): ProviderInfo {
  const name = `${over.id.toUpperCase()}_API_KEY`;
  return {
    prefix: over.id,
    auth: "api_key",
    billing: "api",
    fields: [{ name, label: "API key", secret: true }],
    required_sets: [[name]],
    needs_base_url: false,
    default_model: null,
    live: true,
    ...over,
  };
}

export const anthropicProvider = fakeProvider({ id: "anthropic", label: "Anthropic", default_model: "anthropic/claude-haiku-4-5" });

/** The self-chosen server ("Khác"). */
export const otherProvider = fakeProvider({
  id: "other",
  label: "Khác (tương thích OpenAI)",
  auth: "none",
  fields: [{ name: "TWINLEX_CUSTOM_API_KEY", label: "API key", secret: true }],
  required_sets: [],
  needs_base_url: true,
});

/** An account paid by a plan. */
export const claudeAccount = fakeProvider({
  id: "claude",
  label: "Claude",
  auth: "account",
  billing: "plan",
  fields: [],
  required_sets: [],
});
