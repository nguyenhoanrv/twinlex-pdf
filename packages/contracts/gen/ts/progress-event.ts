// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
// Types of progress-event.schema.json, and `TranslateEventSchema`: a zod validator built from the same schema. The validator checks the shape
// only; the hand-written readers of the app keep their own handling of bad data. The cast is checked by the corpus
// tests of packages/contracts, which run every corpus file through this validator and through ajv.
import * as z from "zod";

/**
 * One stdout line of `twinlex translate --progress-json` (`events.Progress`), flushed at once; logs for people go to stderr. Rust (`translate.rs`) parses each line as a `serde_json::Value` and forwards it on `translate://event`; the web UI casts it. New keys may be added, existing ones never change meaning.
 */
export type TranslateEvent = StageEvent | ProgressEvent | DoneEvent | ErrorEvent;
/**
 * `prepare`: downloading files the run needs and the app does not carry (first use only, once per set of files), before any call that costs money.
 */
export type Stage = "prepare" | "ocr" | "glossary" | "translate";
/**
 * @minItems 4
 * @maxItems 4
 */
export type Box4 = [number, number, number, number];

/**
 * A stage starts.
 */
export interface StageEvent {
  type: "stage";
  stage: Stage;
  message: string;
  /**
   * Always written: USD spent by this run so far, never decreasing, equal to `result.cost_usd` at the last event before `done`; null when a price is unknown or a plan pays.
   */
  cost_usd?: number | null;
}
export interface ProgressEvent {
  type: "progress";
  stage: Stage;
  /**
   * 0 to 100, one decimal.
   */
  percent: number;
  /**
   * Always written; null when the step only knows a percentage.
   */
  current: number | null;
  /**
   * Always written; null when the step only knows a percentage.
   */
  total: number | null;
  message: string;
  /**
   * Always written, as in `stage`.
   */
  cost_usd?: number | null;
}
/**
 * The run finished; written after the `runs.jsonl` line.
 */
export interface DoneEvent {
  type: "done";
  result: TranslateResult;
}
/**
 * `<out>/result.json`, written by the core after every run (also failed and cancelled ones, which go to `last-run.json` when a good translation already exists) and the payload of the `done` progress event. Indent 2. Readers: Rust takes single keys out of a `serde_json::Value` (`status`, `finished_at`, `paragraph_map_error`, `run_ids`, `input`, titles); the web UI casts it; the core reads it as a dict. Every reader must tolerate older files, so only keys written since `status` exists (2026-11-20) are required; each key's description says whether it is always written (maybe null) or may be absent. Key order depends on the path the run took (image pages, rebuild, append, the no-op rebuild each insert some keys at another point), so the order of `properties` is the order of a plain text run, with the keys of the other paths where they most often appear. Keys typed by a definition may be absent: `timing` (failed early), `glossary_usage` (glossary reused or given), `proxy_stats` (failed before the proxy started), `toc` (contents step off or not reached), `figures` (figure-label step off, not reached or no OCR engine), `usage` (no LLM created yet; then also no `cost_usd`), `first_run` (written by append and rebuild: the first translation's figures).
 */
export interface TranslateResult {
  /**
   * Always written: core version.
   */
  version: string;
  /**
   * Always written. A file without it predates the format and has to be translated again.
   */
  status: "ok" | "error" | "cancelled";
  /**
   * Always written: absolute path of the original PDF.
   */
  input: string;
  /**
   * Always written: absolute path of the translation directory.
   */
  out_dir: string;
  /**
   * Always written: pages translated so far (canonical `--pages` string), null for the whole document.
   */
  pages: string | null;
  /**
   * Always written.
   */
  model: string;
  /**
   * Always written; null when the review pass is off.
   */
  review_model: string | null;
  /**
   * Always written since 2026-11-20.
   */
  qps?: number;
  /**
   * Always written since 2026-11-20.
   */
  workers?: number;
  /**
   * Always written since 2026-11-27; missing before (then English).
   */
  source_lang?: "en" | "ja";
  /**
   * Always written since 2026-11-24: the run that wrote this file.
   */
  run_id?: string;
  /**
   * Always written since 2026-11-24: every run still part of this translation (filters `review.jsonl`).
   */
  run_ids?: string[];
  /**
   * May be absent (the run failed before counting pages).
   */
  total_pages?: number;
  /**
   * May be absent (failed early).
   */
  image_mode?: "auto" | "overlay" | "babeldoc";
  timing?: Timing;
  /**
   * May be absent: 1-based pages translated by redrawing an image.
   */
  image_pages?: number[];
  /**
   * May be absent: PDF with the hidden text layer of the image pages.
   */
  vision_layer?: string;
  /**
   * May be absent: path of the OCRed PDF of a scan.
   */
  ocr?: string;
  /**
   * May be absent: path of the glossary report (not written with `--glossary`).
   */
  glossary_report?: string;
  /**
   * May be absent; only `true`.
   */
  glossary_reused?: boolean;
  glossary_usage?: PassUsage;
  /**
   * May be absent (failed early): path of the glossary CSV used.
   */
  glossary?: string;
  /**
   * May be absent: user terms that changed since the last successful run.
   */
  glossary_terms_changed?: string[];
  /**
   * May be absent: core glossary merged with `glossary-user.csv`.
   */
  glossary_effective?: string;
  /**
   * May be absent: overrides that were not applied.
   */
  override_rejected?: RejectedOverride[];
  proxy_stats?: ProxyStats;
  toc?: TocReport;
  figures?: FiguresReport;
  /**
   * May be absent: redraw warnings of image pages.
   */
  layout_warnings?: LayoutWarning[];
  /**
   * May be absent.
   */
  image_untranslated?: PageText[];
  /**
   * May be absent.
   */
  image_unchanged?: PageText[];
  /**
   * May be absent (failed before the PDFs existed): absolute paths of `<name>.vi.*.pdf`.
   */
  outputs?: string[];
  /**
   * May be absent.
   */
  paragraph_map_llm_items?: number;
  /**
   * May be absent: path of `paragraphs.json`.
   */
  paragraph_map?: string;
  /**
   * May be absent.
   */
  paragraph_count?: number;
  /**
   * May be absent: why no paragraph map was built (the translation is still readable).
   */
  paragraph_map_error?: string;
  /**
   * Always written on success since 2026-11-24; null when unknown.
   */
  title?: string | null;
  /**
   * Always written on success since 2026-11-24; null when unknown.
   */
  title_vi?: string | null;
  usage?: Usage;
  /**
   * Written together with `usage`; null when a pass has an unknown price.
   */
  cost_usd?: number | null;
  /**
   * Always written together with `usage` since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription. A null `cost_usd` then means that there is no price, not that it is unknown.
   */
  billing?: "api" | "plan";
  /**
   * May be absent: every model that worked on this translation, in order. Written when the run went on with the paragraphs another model had translated before its calls failed; `model` is the last one.
   */
  models?: string[];
  /**
   * May be absent: written when `cost_usd` is null.
   */
  cost_note?: string;
  /**
   * May be absent: error message of a failed run.
   */
  error?: string;
  /**
   * May be absent: why the run failed, when there is a code for it. Model calls. At once, because no call can succeed any more: `auth`, the key or the sign-in is refused; `plan_limit`, the plan's quota is used up; `billing`, out of money or credits; `gateway`, the model gateway cannot run. At the end, because requests that failed after their retries left paragraphs untranslated: `network`, `rate_limit`, `internal`, or `bad_request` or `truncated` (answers cut at the model's length limit) when nothing was translated at all. In every case the next run translates only what is missing. Files: `disk_full`, `file_access` (no permission, or another program holds the file). `asset_download`: a file the run needs first could not be downloaded; nothing was paid for. An input PDF refused before the run (`pdf_password`, `pdf_broken`, `pdf_translated`) writes no result.json: those codes come only with the `error` event. Other values may be added.
   */
  error_code?: string;
  /**
   * Always written: whole seconds.
   */
  elapsed_s: number;
  /**
   * Written on success since 2026-11-23: parts of a book translated in parts; missing before (then one part).
   */
  segments?: Segment[];
  /**
   * Always written: ISO 8601 with offset.
   */
  finished_at: string;
  /**
   * May be absent (then 0): commit count of the book, as in `paragraphs.json`.
   */
  book_rev?: number;
  /**
   * May be absent; only `true` after a rebuild.
   */
  rebuild?: boolean;
  /**
   * May be absent: pages rebuilt by the last rebuild (empty when nothing had to be rebuilt).
   */
  rebuilt_pages?: string;
  /**
   * May be absent: pages of the last append.
   */
  appended?: string;
  /**
   * May be absent: already translated pages that the last append translated again (`--retranslate`).
   */
  retranslated?: string;
  /**
   * May be absent: how those pages were translated again; `reuse` (translation memory first) or `fresh` (sent to the LLM again).
   */
  retranslate_mode?: "reuse" | "fresh";
  /**
   * May be absent: sha256 of the original PDF (append and rebuild).
   */
  source_sha256?: string;
  first_run?: FirstRun;
}
/**
 * Seconds per measured step (`glossary_s`, `translate_s`, `toc_s`, `figures_s`, `map_s`, `retouch_s`, `ocr_s`, `vision_s`, `render_s`); a step that did not run is absent.
 */
export interface Timing {
  [k: string]: number | undefined;
}
/**
 * Usage of one LLM pass (`LLM.usage_report`).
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
export interface RejectedOverride {
  /**
   * Paragraph id of `overrides.json` (the `source_key` when unknown).
   */
  id: string;
  reason: string;
}
/**
 * Counters of the review proxy. `reviewed`, `rejected` count requests (batches); `changed`, `reviewed_items`, `changed_items` count paragraphs; `override`, `memory`, `resume`, `llm_items` count paragraphs by source. Counters that appear only when used (e.g. `placeholder_retries`) may be added.
 */
export interface ProxyStats {
  requests?: number;
  reviewed?: number;
  changed?: number;
  rejected?: number;
  passthrough?: number;
  errors?: number;
  override?: number;
  memory?: number;
  resume?: number;
  llm_items?: number;
  reviewed_items?: number;
  changed_items?: number;
  [k: string]: number | undefined;
}
/**
 * Two forms: the report of `tocpage.retouch_contents` (`pages`, `skipped`, `scanned`) or `{"error"}` when the step failed. Every key is optional so that both forms (and older files) read.
 */
export interface TocReport {
  /**
   * 1-based pages redrawn.
   */
  pages?: number[];
  /**
   * 1-based contents pages left as they were.
   */
  skipped?: number[];
  scanned?: boolean;
  error?: string;
}
/**
 * Three forms: `{"found": 0, "drawn": []}` when no figure was found, the report of `imagepage.figures.translate_figures` (`found`, `drawn`, `failed`, `skipped_outputs`, `warnings`, `untranslated`), or `{"error"}` when the step failed. Every key is optional so that all forms read.
 */
export interface FiguresReport {
  found?: number;
  drawn?: DrawnFigure[];
  failed?: FailedFigure[];
  /**
   * File names of the outputs the labels could not be drawn on.
   */
  skipped_outputs?: string[];
  warnings?: LayoutWarning[];
  untranslated?: PageText[];
  error?: string;
}
export interface DrawnFigure {
  page: number;
  box: Box4;
}
export interface FailedFigure {
  page: number;
  error: string;
}
export interface LayoutWarning {
  page: number;
  block: number;
  type: string;
  /**
   * First 60 characters.
   */
  text: string;
}
export interface PageText {
  page: number;
  text: string;
}
/**
 * Pass name (`glossary`, `draft`, `review`) to its usage.
 */
export interface Usage {
  [k: string]: PassUsage | undefined;
}
/**
 * One part of a book (`book.segment_of`). Every key is always written.
 */
export interface Segment {
  /**
   * Canonical pages of the part; null for the whole document.
   */
  pages: string | null;
  model: string | null;
  finished_at: string;
  /**
   * Seconds of the steps measured in `timing`.
   */
  translate_s: number;
  /**
   * The rest of `elapsed_s`.
   */
  setup_s: number;
  /**
   * Null when the price is unknown.
   */
  glossary_usd: number | null;
  /**
   * Null when the price is unknown.
   */
  translate_usd: number | null;
}
/**
 * The keys of the first translation's `result.json` among `model`, `review_model`, `glossary_report`, `glossary_usage`, `usage`, `cost_usd`, `billing`, `elapsed_s`, `finished_at`, `proxy_stats`, `timing` that it had.
 */
export interface FirstRun {
  model?: string;
  review_model?: string | null;
  glossary_report?: string;
  glossary_usage?: PassUsage;
  usage?: Usage;
  cost_usd?: number | null;
  billing?: "api" | "plan";
  elapsed_s?: number;
  finished_at?: string;
  proxy_stats?: ProxyStats;
  timing?: Timing;
}
export interface ErrorEvent {
  type: "error";
  message: string;
  /**
   * Always written; null when there is no log yet.
   */
  log_path: string | null;
  /**
   * Always written by the current core: the run was cancelled, not failed.
   */
  cancelled?: boolean;
  /**
   * May be absent: as `error_code` of `result.json` (`auth`, `plan_limit`, `billing`, `gateway`, `network`, `rate_limit`, `truncated`, `pdf_password`, `pdf_broken`, `pdf_translated`, `disk_full`, `file_access`, `asset_download`...).
   */
  code?: string;
}

/** progress-event.schema.json, with references to other schema files inlined. */
export const TranslateEventJsonSchema: z.core.JSONSchema.JSONSchema = {
  "$schema": "http://json-schema.org/draft-07/schema#",
  "$id": "https://twinlex.invalid/contracts/progress-event.schema.json",
  "title": "TranslateEvent",
  "description": "One stdout line of `twinlex translate --progress-json` (`events.Progress`), flushed at once; logs for people go to stderr. Rust (`translate.rs`) parses each line as a `serde_json::Value` and forwards it on `translate://event`; the web UI casts it. New keys may be added, existing ones never change meaning.",
  "type": "object",
  "discriminator": {
    "propertyName": "type"
  },
  "oneOf": [
    {
      "title": "StageEvent",
      "description": "A stage starts.",
      "type": "object",
      "required": [
        "type",
        "stage",
        "message"
      ],
      "properties": {
        "type": {
          "type": "string",
          "const": "stage"
        },
        "stage": {
          "$ref": "#/definitions/Stage"
        },
        "message": {
          "type": "string"
        },
        "cost_usd": {
          "description": "Always written: USD spent by this run so far, never decreasing, equal to `result.cost_usd` at the last event before `done`; null when a price is unknown or a plan pays.",
          "type": [
            "number",
            "null"
          ]
        }
      }
    },
    {
      "title": "ProgressEvent",
      "type": "object",
      "required": [
        "type",
        "stage",
        "percent",
        "current",
        "total",
        "message"
      ],
      "properties": {
        "type": {
          "type": "string",
          "const": "progress"
        },
        "stage": {
          "$ref": "#/definitions/Stage"
        },
        "percent": {
          "description": "0 to 100, one decimal.",
          "type": "number",
          "minimum": 0,
          "maximum": 100
        },
        "current": {
          "description": "Always written; null when the step only knows a percentage.",
          "type": [
            "integer",
            "null"
          ],
          "minimum": 0
        },
        "total": {
          "description": "Always written; null when the step only knows a percentage.",
          "type": [
            "integer",
            "null"
          ],
          "minimum": 0
        },
        "message": {
          "type": "string"
        },
        "cost_usd": {
          "description": "Always written, as in `stage`.",
          "type": [
            "number",
            "null"
          ]
        }
      }
    },
    {
      "title": "DoneEvent",
      "description": "The run finished; written after the `runs.jsonl` line.",
      "type": "object",
      "required": [
        "type",
        "result"
      ],
      "properties": {
        "type": {
          "type": "string",
          "const": "done"
        },
        "result": {
          "$ref": "#/definitions/TranslateResult"
        }
      }
    },
    {
      "title": "ErrorEvent",
      "type": "object",
      "required": [
        "type",
        "message",
        "log_path"
      ],
      "properties": {
        "type": {
          "type": "string",
          "const": "error"
        },
        "message": {
          "type": "string"
        },
        "log_path": {
          "description": "Always written; null when there is no log yet.",
          "type": [
            "string",
            "null"
          ]
        },
        "cancelled": {
          "description": "Always written by the current core: the run was cancelled, not failed.",
          "type": "boolean"
        },
        "code": {
          "description": "May be absent: as `error_code` of `result.json` (`auth`, `plan_limit`, `billing`, `gateway`, `network`, `rate_limit`, `truncated`, `pdf_password`, `pdf_broken`, `pdf_translated`, `disk_full`, `file_access`, `asset_download`...).",
          "type": "string"
        }
      }
    }
  ],
  "definitions": {
    "Stage": {
      "description": "`prepare`: downloading files the run needs and the app does not carry (first use only, once per set of files), before any call that costs money.",
      "type": "string",
      "enum": [
        "prepare",
        "ocr",
        "glossary",
        "translate"
      ]
    },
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
    },
    "Usage": {
      "description": "Pass name (`glossary`, `draft`, `review`) to its usage.",
      "type": "object",
      "additionalProperties": {
        "$ref": "#/definitions/PassUsage"
      }
    },
    "Timing": {
      "description": "Seconds per measured step (`glossary_s`, `translate_s`, `toc_s`, `figures_s`, `map_s`, `retouch_s`, `ocr_s`, `vision_s`, `render_s`); a step that did not run is absent.",
      "type": "object",
      "additionalProperties": {
        "type": "number"
      }
    },
    "ProxyStats": {
      "description": "Counters of the review proxy. `reviewed`, `rejected` count requests (batches); `changed`, `reviewed_items`, `changed_items` count paragraphs; `override`, `memory`, `resume`, `llm_items` count paragraphs by source. Counters that appear only when used (e.g. `placeholder_retries`) may be added.",
      "type": "object",
      "additionalProperties": {
        "type": "integer",
        "minimum": 0
      },
      "properties": {
        "requests": {
          "type": "integer",
          "minimum": 0
        },
        "reviewed": {
          "type": "integer",
          "minimum": 0
        },
        "changed": {
          "type": "integer",
          "minimum": 0
        },
        "rejected": {
          "type": "integer",
          "minimum": 0
        },
        "passthrough": {
          "type": "integer",
          "minimum": 0
        },
        "errors": {
          "type": "integer",
          "minimum": 0
        },
        "override": {
          "type": "integer",
          "minimum": 0
        },
        "memory": {
          "type": "integer",
          "minimum": 0
        },
        "resume": {
          "type": "integer",
          "minimum": 0
        },
        "llm_items": {
          "type": "integer",
          "minimum": 0
        },
        "reviewed_items": {
          "type": "integer",
          "minimum": 0
        },
        "changed_items": {
          "type": "integer",
          "minimum": 0
        }
      }
    },
    "RejectedOverride": {
      "type": "object",
      "required": [
        "id",
        "reason"
      ],
      "properties": {
        "id": {
          "description": "Paragraph id of `overrides.json` (the `source_key` when unknown).",
          "type": "string"
        },
        "reason": {
          "type": "string"
        }
      }
    },
    "TocReport": {
      "description": "Two forms: the report of `tocpage.retouch_contents` (`pages`, `skipped`, `scanned`) or `{\"error\"}` when the step failed. Every key is optional so that both forms (and older files) read.",
      "type": "object",
      "properties": {
        "pages": {
          "description": "1-based pages redrawn.",
          "type": "array",
          "items": {
            "type": "integer",
            "minimum": 1
          }
        },
        "skipped": {
          "description": "1-based contents pages left as they were.",
          "type": "array",
          "items": {
            "type": "integer",
            "minimum": 1
          }
        },
        "scanned": {
          "type": "boolean"
        },
        "error": {
          "type": "string"
        }
      }
    },
    "FiguresReport": {
      "description": "Three forms: `{\"found\": 0, \"drawn\": []}` when no figure was found, the report of `imagepage.figures.translate_figures` (`found`, `drawn`, `failed`, `skipped_outputs`, `warnings`, `untranslated`), or `{\"error\"}` when the step failed. Every key is optional so that all forms read.",
      "type": "object",
      "properties": {
        "found": {
          "type": "integer",
          "minimum": 0
        },
        "drawn": {
          "type": "array",
          "items": {
            "$ref": "#/definitions/DrawnFigure"
          }
        },
        "failed": {
          "type": "array",
          "items": {
            "$ref": "#/definitions/FailedFigure"
          }
        },
        "skipped_outputs": {
          "description": "File names of the outputs the labels could not be drawn on.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "warnings": {
          "type": "array",
          "items": {
            "$ref": "#/definitions/LayoutWarning"
          }
        },
        "untranslated": {
          "type": "array",
          "items": {
            "$ref": "#/definitions/PageText"
          }
        },
        "error": {
          "type": "string"
        }
      }
    },
    "DrawnFigure": {
      "type": "object",
      "required": [
        "page",
        "box"
      ],
      "properties": {
        "page": {
          "type": "integer",
          "minimum": 1
        },
        "box": {
          "$ref": "#/definitions/Box4"
        }
      }
    },
    "FailedFigure": {
      "type": "object",
      "required": [
        "page",
        "error"
      ],
      "properties": {
        "page": {
          "type": "integer",
          "minimum": 1
        },
        "error": {
          "type": "string"
        }
      }
    },
    "LayoutWarning": {
      "type": "object",
      "required": [
        "page",
        "block",
        "type",
        "text"
      ],
      "properties": {
        "page": {
          "type": "integer",
          "minimum": 1
        },
        "block": {
          "type": "integer",
          "minimum": 0
        },
        "type": {
          "type": "string"
        },
        "text": {
          "description": "First 60 characters.",
          "type": "string"
        }
      }
    },
    "PageText": {
      "type": "object",
      "required": [
        "page",
        "text"
      ],
      "properties": {
        "page": {
          "type": "integer",
          "minimum": 1
        },
        "text": {
          "type": "string"
        }
      }
    },
    "Segment": {
      "description": "One part of a book (`book.segment_of`). Every key is always written.",
      "type": "object",
      "required": [
        "pages",
        "model",
        "finished_at",
        "translate_s",
        "setup_s",
        "glossary_usd",
        "translate_usd"
      ],
      "properties": {
        "pages": {
          "description": "Canonical pages of the part; null for the whole document.",
          "type": [
            "string",
            "null"
          ]
        },
        "model": {
          "type": [
            "string",
            "null"
          ]
        },
        "finished_at": {
          "type": "string"
        },
        "translate_s": {
          "description": "Seconds of the steps measured in `timing`.",
          "type": "number"
        },
        "setup_s": {
          "description": "The rest of `elapsed_s`.",
          "type": "number"
        },
        "glossary_usd": {
          "description": "Null when the price is unknown.",
          "type": [
            "number",
            "null"
          ]
        },
        "translate_usd": {
          "description": "Null when the price is unknown.",
          "type": [
            "number",
            "null"
          ]
        }
      }
    },
    "FirstRun": {
      "description": "The keys of the first translation's `result.json` among `model`, `review_model`, `glossary_report`, `glossary_usage`, `usage`, `cost_usd`, `billing`, `elapsed_s`, `finished_at`, `proxy_stats`, `timing` that it had.",
      "type": "object",
      "properties": {
        "model": {
          "type": "string"
        },
        "review_model": {
          "type": [
            "string",
            "null"
          ]
        },
        "glossary_report": {
          "type": "string"
        },
        "glossary_usage": {
          "$ref": "#/definitions/PassUsage"
        },
        "usage": {
          "$ref": "#/definitions/Usage"
        },
        "cost_usd": {
          "type": [
            "number",
            "null"
          ]
        },
        "billing": {
          "type": "string",
          "enum": [
            "api",
            "plan"
          ]
        },
        "elapsed_s": {
          "type": "integer",
          "minimum": 0
        },
        "finished_at": {
          "type": "string"
        },
        "proxy_stats": {
          "$ref": "#/definitions/ProxyStats"
        },
        "timing": {
          "$ref": "#/definitions/Timing"
        }
      }
    },
    "Box4": {
      "type": "array",
      "items": {
        "type": "number"
      },
      "minItems": 4,
      "maxItems": 4
    },
    "TranslateResult": {
      "title": "TranslateResult",
      "description": "`<out>/result.json`, written by the core after every run (also failed and cancelled ones, which go to `last-run.json` when a good translation already exists) and the payload of the `done` progress event. Indent 2. Readers: Rust takes single keys out of a `serde_json::Value` (`status`, `finished_at`, `paragraph_map_error`, `run_ids`, `input`, titles); the web UI casts it; the core reads it as a dict. Every reader must tolerate older files, so only keys written since `status` exists (2026-11-20) are required; each key's description says whether it is always written (maybe null) or may be absent. Key order depends on the path the run took (image pages, rebuild, append, the no-op rebuild each insert some keys at another point), so the order of `properties` is the order of a plain text run, with the keys of the other paths where they most often appear. Keys typed by a definition may be absent: `timing` (failed early), `glossary_usage` (glossary reused or given), `proxy_stats` (failed before the proxy started), `toc` (contents step off or not reached), `figures` (figure-label step off, not reached or no OCR engine), `usage` (no LLM created yet; then also no `cost_usd`), `first_run` (written by append and rebuild: the first translation's figures).",
      "type": "object",
      "required": [
        "version",
        "status",
        "input",
        "out_dir",
        "pages",
        "model",
        "review_model",
        "elapsed_s",
        "finished_at"
      ],
      "properties": {
        "version": {
          "description": "Always written: core version.",
          "type": "string"
        },
        "status": {
          "description": "Always written. A file without it predates the format and has to be translated again.",
          "type": "string",
          "enum": [
            "ok",
            "error",
            "cancelled"
          ]
        },
        "input": {
          "description": "Always written: absolute path of the original PDF.",
          "type": "string"
        },
        "out_dir": {
          "description": "Always written: absolute path of the translation directory.",
          "type": "string"
        },
        "pages": {
          "description": "Always written: pages translated so far (canonical `--pages` string), null for the whole document.",
          "type": [
            "string",
            "null"
          ]
        },
        "model": {
          "description": "Always written.",
          "type": "string"
        },
        "review_model": {
          "description": "Always written; null when the review pass is off.",
          "type": [
            "string",
            "null"
          ]
        },
        "qps": {
          "description": "Always written since 2026-11-20.",
          "type": "number"
        },
        "workers": {
          "description": "Always written since 2026-11-20.",
          "type": "integer",
          "minimum": 0
        },
        "source_lang": {
          "description": "Always written since 2026-11-27; missing before (then English).",
          "type": "string",
          "enum": [
            "en",
            "ja"
          ]
        },
        "run_id": {
          "description": "Always written since 2026-11-24: the run that wrote this file.",
          "type": "string"
        },
        "run_ids": {
          "description": "Always written since 2026-11-24: every run still part of this translation (filters `review.jsonl`).",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "total_pages": {
          "description": "May be absent (the run failed before counting pages).",
          "type": "integer",
          "minimum": 0
        },
        "image_mode": {
          "description": "May be absent (failed early).",
          "type": "string",
          "enum": [
            "auto",
            "overlay",
            "babeldoc"
          ]
        },
        "timing": {
          "$ref": "#/definitions/Timing"
        },
        "image_pages": {
          "description": "May be absent: 1-based pages translated by redrawing an image.",
          "type": "array",
          "items": {
            "type": "integer",
            "minimum": 1
          }
        },
        "vision_layer": {
          "description": "May be absent: PDF with the hidden text layer of the image pages.",
          "type": "string"
        },
        "ocr": {
          "description": "May be absent: path of the OCRed PDF of a scan.",
          "type": "string"
        },
        "glossary_report": {
          "description": "May be absent: path of the glossary report (not written with `--glossary`).",
          "type": "string"
        },
        "glossary_reused": {
          "description": "May be absent; only `true`.",
          "type": "boolean"
        },
        "glossary_usage": {
          "$ref": "#/definitions/PassUsage"
        },
        "glossary": {
          "description": "May be absent (failed early): path of the glossary CSV used.",
          "type": "string"
        },
        "glossary_terms_changed": {
          "description": "May be absent: user terms that changed since the last successful run.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "glossary_effective": {
          "description": "May be absent: core glossary merged with `glossary-user.csv`.",
          "type": "string"
        },
        "override_rejected": {
          "description": "May be absent: overrides that were not applied.",
          "type": "array",
          "items": {
            "$ref": "#/definitions/RejectedOverride"
          }
        },
        "proxy_stats": {
          "$ref": "#/definitions/ProxyStats"
        },
        "toc": {
          "$ref": "#/definitions/TocReport"
        },
        "figures": {
          "$ref": "#/definitions/FiguresReport"
        },
        "layout_warnings": {
          "description": "May be absent: redraw warnings of image pages.",
          "type": "array",
          "items": {
            "$ref": "#/definitions/LayoutWarning"
          }
        },
        "image_untranslated": {
          "description": "May be absent.",
          "type": "array",
          "items": {
            "$ref": "#/definitions/PageText"
          }
        },
        "image_unchanged": {
          "description": "May be absent.",
          "type": "array",
          "items": {
            "$ref": "#/definitions/PageText"
          }
        },
        "outputs": {
          "description": "May be absent (failed before the PDFs existed): absolute paths of `<name>.vi.*.pdf`.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "paragraph_map_llm_items": {
          "description": "May be absent.",
          "type": "integer",
          "minimum": 0
        },
        "paragraph_map": {
          "description": "May be absent: path of `paragraphs.json`.",
          "type": "string"
        },
        "paragraph_count": {
          "description": "May be absent.",
          "type": "integer",
          "minimum": 0
        },
        "paragraph_map_error": {
          "description": "May be absent: why no paragraph map was built (the translation is still readable).",
          "type": "string"
        },
        "title": {
          "description": "Always written on success since 2026-11-24; null when unknown.",
          "type": [
            "string",
            "null"
          ]
        },
        "title_vi": {
          "description": "Always written on success since 2026-11-24; null when unknown.",
          "type": [
            "string",
            "null"
          ]
        },
        "usage": {
          "$ref": "#/definitions/Usage"
        },
        "cost_usd": {
          "description": "Written together with `usage`; null when a pass has an unknown price.",
          "type": [
            "number",
            "null"
          ]
        },
        "billing": {
          "description": "Always written together with `usage` since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription. A null `cost_usd` then means that there is no price, not that it is unknown.",
          "type": "string",
          "enum": [
            "api",
            "plan"
          ]
        },
        "models": {
          "description": "May be absent: every model that worked on this translation, in order. Written when the run went on with the paragraphs another model had translated before its calls failed; `model` is the last one.",
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "cost_note": {
          "description": "May be absent: written when `cost_usd` is null.",
          "type": "string"
        },
        "error": {
          "description": "May be absent: error message of a failed run.",
          "type": "string"
        },
        "error_code": {
          "description": "May be absent: why the run failed, when there is a code for it. Model calls. At once, because no call can succeed any more: `auth`, the key or the sign-in is refused; `plan_limit`, the plan's quota is used up; `billing`, out of money or credits; `gateway`, the model gateway cannot run. At the end, because requests that failed after their retries left paragraphs untranslated: `network`, `rate_limit`, `internal`, or `bad_request` or `truncated` (answers cut at the model's length limit) when nothing was translated at all. In every case the next run translates only what is missing. Files: `disk_full`, `file_access` (no permission, or another program holds the file). `asset_download`: a file the run needs first could not be downloaded; nothing was paid for. An input PDF refused before the run (`pdf_password`, `pdf_broken`, `pdf_translated`) writes no result.json: those codes come only with the `error` event. Other values may be added.",
          "type": "string"
        },
        "elapsed_s": {
          "description": "Always written: whole seconds.",
          "type": "integer",
          "minimum": 0
        },
        "segments": {
          "description": "Written on success since 2026-11-23: parts of a book translated in parts; missing before (then one part).",
          "type": "array",
          "items": {
            "$ref": "#/definitions/Segment"
          }
        },
        "finished_at": {
          "description": "Always written: ISO 8601 with offset.",
          "type": "string"
        },
        "book_rev": {
          "description": "May be absent (then 0): commit count of the book, as in `paragraphs.json`.",
          "type": "integer",
          "minimum": 0
        },
        "rebuild": {
          "description": "May be absent; only `true` after a rebuild.",
          "type": "boolean"
        },
        "rebuilt_pages": {
          "description": "May be absent: pages rebuilt by the last rebuild (empty when nothing had to be rebuilt).",
          "type": "string"
        },
        "appended": {
          "description": "May be absent: pages of the last append.",
          "type": "string"
        },
        "retranslated": {
          "description": "May be absent: already translated pages that the last append translated again (`--retranslate`).",
          "type": "string"
        },
        "retranslate_mode": {
          "description": "May be absent: how those pages were translated again; `reuse` (translation memory first) or `fresh` (sent to the LLM again).",
          "enum": [
            "reuse",
            "fresh"
          ]
        },
        "source_sha256": {
          "description": "May be absent: sha256 of the original PDF (append and rebuild).",
          "type": "string"
        },
        "first_run": {
          "$ref": "#/definitions/FirstRun"
        }
      }
    }
  }
};

export const TranslateEventSchema = z.fromJSONSchema(TranslateEventJsonSchema) as z.ZodType<TranslateEvent>;
