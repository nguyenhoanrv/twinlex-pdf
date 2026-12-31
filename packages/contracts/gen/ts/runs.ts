// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
// Types of runs.schema.json, and `RunRecordSchema`: a zod validator built from the same schema. The validator checks the shape
// only; the hand-written readers of the app keep their own handling of bad data. The cast is checked by the corpus
// tests of packages/contracts, which run every corpus file through this validator and through ajv.
import * as z from "zod";

/**
 * One line of `<out>/runs.jsonl`, the run ledger (`runs.py`): one line per translate, append or rebuild run, including failed and cancelled ones; only appended to. Read by Rust (`parse_runs`, line by line: a broken line is skipped) for the Statistics screen and the estimates. Keys in the order `Run.record` writes them. Fields Rust reads as optional are not required even when always written.
 */
export interface RunRecord {
  /**
   * Start time plus a random part, e.g. `20261127T214200-e55ce2`.
   */
  run_id: string;
  kind: "translate" | "append" | "rebuild";
  status: "ok" | "error" | "cancelled";
  /**
   * Always written; missing in lines written before 2026-11-27 (then English).
   */
  source_lang?: "en" | "ja";
  /**
   * ISO 8601 with offset.
   */
  started_at: string;
  /**
   * ISO 8601 with offset.
   */
  finished_at: string;
  /**
   * Always written, may be null.
   */
  model?: string | null;
  /**
   * Always written; null when the review pass is off.
   */
  review_model?: string | null;
  /**
   * Pages of this run (1-based `--pages` string).
   */
  pages: string;
  page_count: number;
  /**
   * Characters of the text layer of those pages (the counter of `ocr.py`).
   */
  chars: number;
  /**
   * Always the three passes `glossary`, `draft`, `review` (all zero when a pass made no call).
   */
  usage: {
    [k: string]: PassUsage | undefined;
  };
  /**
   * Always written; null when a pass has an unknown price or was paid by a plan.
   */
  cost_usd?: number | null;
  /**
   * Always written since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription.
   */
  billing?: "api" | "plan";
  /**
   * Seconds per step: `ocr_s`, `glossary_s`, `translate_s`, `map_s` always present (null when the step did not run), plus any other measured step.
   */
  timing: {
    [k: string]: number | null | undefined;
  };
  reviewed_items: number;
  changed_items: number;
  /**
   * Only when the run first downloaded files it needs (stage `prepare`): seconds of `finished_at` - `started_at` that say nothing about the speed of translating.
   */
  download_s?: number;
}
/**
 * Usage of one LLM pass (`LLM.usage_report`).
 *
 * This interface was referenced by `RunRecord`'s JSON-Schema
 * via the `definition` "PassUsage".
 */
export interface PassUsage {
  prompt_tokens: number;
  completion_tokens: number;
  calls: number;
  /**
   * Always written; null when a call has no known price (neither the provider nor the catalog has one) or was paid by a plan.
   */
  cost_usd?: number | null;
  /**
   * Always written since 2026-12-24, missing before (then `api`): who paid the calls of this pass, an API key or a subscription (`plan`; then `cost_usd` is null because such a call has no price of its own).
   */
  billing?: "api" | "plan";
}

/** runs.schema.json, with references to other schema files inlined. */
export const RunRecordJsonSchema: z.core.JSONSchema.JSONSchema = {
  "$schema": "http://json-schema.org/draft-07/schema#",
  "$id": "https://twinlex.invalid/contracts/runs.schema.json",
  "title": "RunRecord",
  "description": "One line of `<out>/runs.jsonl`, the run ledger (`runs.py`): one line per translate, append or rebuild run, including failed and cancelled ones; only appended to. Read by Rust (`parse_runs`, line by line: a broken line is skipped) for the Statistics screen and the estimates. Keys in the order `Run.record` writes them. Fields Rust reads as optional are not required even when always written.",
  "type": "object",
  "required": [
    "run_id",
    "kind",
    "status",
    "started_at",
    "finished_at",
    "pages",
    "page_count",
    "chars",
    "usage",
    "timing",
    "reviewed_items",
    "changed_items"
  ],
  "properties": {
    "run_id": {
      "description": "Start time plus a random part, e.g. `20261127T214200-e55ce2`.",
      "type": "string"
    },
    "kind": {
      "type": "string",
      "enum": [
        "translate",
        "append",
        "rebuild"
      ]
    },
    "status": {
      "type": "string",
      "enum": [
        "ok",
        "error",
        "cancelled"
      ]
    },
    "source_lang": {
      "description": "Always written; missing in lines written before 2026-11-27 (then English).",
      "type": "string",
      "enum": [
        "en",
        "ja"
      ]
    },
    "started_at": {
      "description": "ISO 8601 with offset.",
      "type": "string"
    },
    "finished_at": {
      "description": "ISO 8601 with offset.",
      "type": "string"
    },
    "model": {
      "description": "Always written, may be null.",
      "type": [
        "string",
        "null"
      ]
    },
    "review_model": {
      "description": "Always written; null when the review pass is off.",
      "type": [
        "string",
        "null"
      ]
    },
    "pages": {
      "description": "Pages of this run (1-based `--pages` string).",
      "type": "string"
    },
    "page_count": {
      "type": "integer",
      "minimum": 0,
      "maximum": 4294967295
    },
    "chars": {
      "description": "Characters of the text layer of those pages (the counter of `ocr.py`).",
      "type": "integer",
      "minimum": 0
    },
    "usage": {
      "description": "Always the three passes `glossary`, `draft`, `review` (all zero when a pass made no call).",
      "type": "object",
      "additionalProperties": {
        "$ref": "#/definitions/PassUsage"
      }
    },
    "cost_usd": {
      "description": "Always written; null when a pass has an unknown price or was paid by a plan.",
      "type": [
        "number",
        "null"
      ]
    },
    "billing": {
      "description": "Always written since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription.",
      "type": "string",
      "enum": [
        "api",
        "plan"
      ]
    },
    "timing": {
      "description": "Seconds per step: `ocr_s`, `glossary_s`, `translate_s`, `map_s` always present (null when the step did not run), plus any other measured step.",
      "type": "object",
      "additionalProperties": {
        "type": [
          "number",
          "null"
        ]
      }
    },
    "reviewed_items": {
      "type": "integer",
      "minimum": 0
    },
    "changed_items": {
      "type": "integer",
      "minimum": 0
    },
    "download_s": {
      "description": "Only when the run first downloaded files it needs (stage `prepare`): seconds of `finished_at` - `started_at` that say nothing about the speed of translating.",
      "type": "number",
      "minimum": 0
    }
  },
  "definitions": {
    "PassUsage": {
      "description": "Usage of one LLM pass (`LLM.usage_report`).",
      "type": "object",
      "required": [
        "prompt_tokens",
        "completion_tokens",
        "calls"
      ],
      "properties": {
        "prompt_tokens": {
          "type": "integer",
          "minimum": 0
        },
        "completion_tokens": {
          "type": "integer",
          "minimum": 0
        },
        "calls": {
          "type": "integer",
          "minimum": 0
        },
        "cost_usd": {
          "description": "Always written; null when a call has no known price (neither the provider nor the catalog has one) or was paid by a plan.",
          "type": [
            "number",
            "null"
          ]
        },
        "billing": {
          "description": "Always written since 2026-12-24, missing before (then `api`): who paid the calls of this pass, an API key or a subscription (`plan`; then `cost_usd` is null because such a call has no price of its own).",
          "type": "string",
          "enum": [
            "api",
            "plan"
          ]
        }
      }
    }
  }
};

export const RunRecordSchema = z.fromJSONSchema(RunRecordJsonSchema) as z.ZodType<RunRecord>;
