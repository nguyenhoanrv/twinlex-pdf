// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
// Types of model-catalog.schema.json, and `ModelCatalogSchema`: a zod validator built from the same schema. The validator checks the shape
// only; the hand-written readers of the app keep their own handling of bad data. The cast is checked by the corpus
// tests of packages/contracts, which run every corpus file through this validator and through ajv.
import * as z from "zod";

/**
 * The one stdout line of `twinlex catalog`, which is the answer of `twinlex-gateway catalog` unchanged: the provider table, plus the models of one provider when `--provider` is given (from the gateway's bundled list, or from the provider itself with `--live`). Rust forwards it unchanged to the web UI.
 */
export interface ModelCatalog {
  /**
   * Every provider and account the app offers, in display order.
   */
  providers: ProviderInfo[];
  /**
   * The provider the models belong to; null when no `--provider` was given.
   */
  provider: string | null;
  /**
   * Models of `provider`; null when no `--provider` was given.
   */
  models: ModelInfo[] | null;
  /**
   * `registry`: the gateway's bundled list (suggestions, fixed by its version); `live`: what the provider reports now. Null when no `--provider` was given.
   */
  source: "registry" | "live" | null;
}
/**
 * This interface was referenced by `ModelCatalog`'s JSON-Schema
 * via the `definition` "ProviderInfo".
 */
export interface ProviderInfo {
  /**
   * Stable id used by `--provider` and the app's settings (`other` is the self-chosen endpoint).
   */
  id: string;
  label: string;
  /**
   * Model prefix: models of this provider are written `<prefix>/<name>`. The prefix alone decides who pays (`anthropic`: the API key, `claude`: the signed-in account).
   */
  prefix: string;
  /**
   * `api_key`: the variables in `fields`; `account`: a sign-in (`twinlex-gateway login <id>`), no variables; `none`: no key needed, though one can be given in `fields`.
   */
  auth: "api_key" | "account" | "none";
  /**
   * `plan`: calls use up a subscription and have no price of their own.
   */
  billing: "api" | "plan";
  /**
   * What the user fills in, in display order.
   */
  fields: ProviderField[];
  /**
   * Sets of variables: the provider is configured when every variable of any one set has a value. Empty when nothing is required.
   */
  required_sets: string[][];
  needs_base_url: boolean;
  /**
   * Model suggested first; null when the user must choose one.
   */
  default_model: string | null;
  /**
   * Whether `--live` works for this provider.
   */
  live: boolean;
}
/**
 * This interface was referenced by `ModelCatalog`'s JSON-Schema
 * via the `definition` "ProviderField".
 */
export interface ProviderField {
  /**
   * Environment variable that carries the value (`TWINLEX_CUSTOM_API_KEY` for `other`, never `OPENAI_API_KEY`).
   */
  name: string;
  label: string;
  /**
   * True for a key: never shown, logged or written to `settings.json`.
   */
  secret: boolean;
}
/**
 * This interface was referenced by `ModelCatalog`'s JSON-Schema
 * via the `definition` "ModelInfo".
 */
export interface ModelInfo {
  /**
   * Model name to use, `<prefix>/<name>`.
   */
  id: string;
  /**
   * Name to show.
   */
  name: string;
  /**
   * USD per million input tokens; null when unknown, and for plans.
   */
  price_in: number | null;
  /**
   * USD per million output tokens; null when unknown, and for plans.
   */
  price_out: number | null;
  max_input_tokens: number | null;
  /**
   * True when the model can translate text, false when its name says it cannot (speech, image, embedding, guard...), null when unknown (live lists keep such models, the UI labels them).
   */
  chat: boolean | null;
}

/** model-catalog.schema.json, with references to other schema files inlined. */
export const ModelCatalogJsonSchema: z.core.JSONSchema.JSONSchema = {
  "$schema": "http://json-schema.org/draft-07/schema#",
  "$id": "https://twinlex.invalid/contracts/model-catalog.schema.json",
  "title": "ModelCatalog",
  "description": "The one stdout line of `twinlex catalog`, which is the answer of `twinlex-gateway catalog` unchanged: the provider table, plus the models of one provider when `--provider` is given (from the gateway's bundled list, or from the provider itself with `--live`). Rust forwards it unchanged to the web UI.",
  "type": "object",
  "required": [
    "providers",
    "provider",
    "models",
    "source"
  ],
  "additionalProperties": false,
  "properties": {
    "providers": {
      "description": "Every provider and account the app offers, in display order.",
      "type": "array",
      "items": {
        "$ref": "#/definitions/ProviderInfo"
      }
    },
    "provider": {
      "description": "The provider the models belong to; null when no `--provider` was given.",
      "type": [
        "string",
        "null"
      ]
    },
    "models": {
      "description": "Models of `provider`; null when no `--provider` was given.",
      "type": [
        "array",
        "null"
      ],
      "items": {
        "$ref": "#/definitions/ModelInfo"
      }
    },
    "source": {
      "description": "`registry`: the gateway's bundled list (suggestions, fixed by its version); `live`: what the provider reports now. Null when no `--provider` was given.",
      "type": [
        "string",
        "null"
      ],
      "enum": [
        "registry",
        "live",
        null
      ]
    }
  },
  "definitions": {
    "ProviderInfo": {
      "type": "object",
      "required": [
        "id",
        "label",
        "prefix",
        "auth",
        "billing",
        "fields",
        "required_sets",
        "needs_base_url",
        "default_model",
        "live"
      ],
      "additionalProperties": false,
      "properties": {
        "id": {
          "description": "Stable id used by `--provider` and the app's settings (`other` is the self-chosen endpoint).",
          "type": "string"
        },
        "label": {
          "type": "string"
        },
        "prefix": {
          "description": "Model prefix: models of this provider are written `<prefix>/<name>`. The prefix alone decides who pays (`anthropic`: the API key, `claude`: the signed-in account).",
          "type": "string"
        },
        "auth": {
          "description": "`api_key`: the variables in `fields`; `account`: a sign-in (`twinlex-gateway login <id>`), no variables; `none`: no key needed, though one can be given in `fields`.",
          "type": "string",
          "enum": [
            "api_key",
            "account",
            "none"
          ]
        },
        "billing": {
          "description": "`plan`: calls use up a subscription and have no price of their own.",
          "type": "string",
          "enum": [
            "api",
            "plan"
          ]
        },
        "fields": {
          "description": "What the user fills in, in display order.",
          "type": "array",
          "items": {
            "$ref": "#/definitions/ProviderField"
          }
        },
        "required_sets": {
          "description": "Sets of variables: the provider is configured when every variable of any one set has a value. Empty when nothing is required.",
          "type": "array",
          "items": {
            "type": "array",
            "items": {
              "type": "string"
            }
          }
        },
        "needs_base_url": {
          "type": "boolean"
        },
        "default_model": {
          "description": "Model suggested first; null when the user must choose one.",
          "type": [
            "string",
            "null"
          ]
        },
        "live": {
          "description": "Whether `--live` works for this provider.",
          "type": "boolean"
        }
      }
    },
    "ProviderField": {
      "type": "object",
      "required": [
        "name",
        "label",
        "secret"
      ],
      "additionalProperties": false,
      "properties": {
        "name": {
          "description": "Environment variable that carries the value (`TWINLEX_CUSTOM_API_KEY` for `other`, never `OPENAI_API_KEY`).",
          "type": "string"
        },
        "label": {
          "type": "string"
        },
        "secret": {
          "description": "True for a key: never shown, logged or written to `settings.json`.",
          "type": "boolean"
        }
      }
    },
    "ModelInfo": {
      "type": "object",
      "required": [
        "id",
        "name",
        "price_in",
        "price_out",
        "max_input_tokens",
        "chat"
      ],
      "additionalProperties": false,
      "properties": {
        "id": {
          "description": "Model name to use, `<prefix>/<name>`.",
          "type": "string"
        },
        "name": {
          "description": "Name to show.",
          "type": "string"
        },
        "price_in": {
          "description": "USD per million input tokens; null when unknown, and for plans.",
          "type": [
            "number",
            "null"
          ],
          "minimum": 0
        },
        "price_out": {
          "description": "USD per million output tokens; null when unknown, and for plans.",
          "type": [
            "number",
            "null"
          ],
          "minimum": 0
        },
        "max_input_tokens": {
          "type": [
            "integer",
            "null"
          ],
          "minimum": 0
        },
        "chat": {
          "description": "True when the model can translate text, false when its name says it cannot (speech, image, embedding, guard...), null when unknown (live lists keep such models, the UI labels them).",
          "type": [
            "boolean",
            "null"
          ]
        }
      }
    }
  }
};

export const ModelCatalogSchema = z.fromJSONSchema(ModelCatalogJsonSchema) as z.ZodType<ModelCatalog>;
