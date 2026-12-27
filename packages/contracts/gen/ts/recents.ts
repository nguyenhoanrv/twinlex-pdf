// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
// Types of recents.schema.json, and `RecentsFileSchema`: a zod validator built from the same schema. The validator checks the shape
// only; the hand-written readers of the app keep their own handling of bad data. The cast is checked by the corpus
// tests of packages/contracts, which run every corpus file through this validator and through ajv.
import * as z from "zod";

/**
 * `new`: opened but never translated; `needs_retranslate`: `result.json` is not in the core's current format.
 */
export type RecentStatus = "new" | "ok" | "error" | "needs_retranslate";
/**
 * `recents.json` in the app's data directory: the library. Written and read only by Rust (`recents.rs`); the web UI gets `RecentView` items over IPC. Each item is read on its own: an item this version cannot read is kept verbatim and written back, so items may carry unknown keys.
 */
export type RecentsFile = RecentEntry[];

export interface RecentEntry {
  /**
   * Absolute path of the original PDF.
   */
  pdf: string;
  /**
   * Absolute path of the translation directory.
   */
  out_dir: string;
  /**
   * ISO 8601 date of the translation.
   */
  date: string;
  /**
   * Always written (null when unknown); read as optional.
   */
  total_pages?: number | null;
  /**
   * Always written (null when unknown); read as optional.
   */
  model?: string | null;
  /**
   * Always written: translated pages as a `--pages` string, null for the whole document; read as optional.
   */
  pages?: string | null;
  status: RecentStatus;
  /**
   * ISO 8601 time of the last opening; the library is sorted by it.
   */
  opened_at: string;
  /**
   * Always written (null when never read); missing in older files. 1-based page being read, set only by `set_last_page`.
   */
  last_page?: number | null;
  /**
   * Always written (null when never read); missing in older files.
   */
  last_read_at?: string | null;
  /**
   * Always written (null when unknown); missing in older files. Title from `result.json`, cleaned and cut to 300 characters.
   */
  title?: string | null;
  /**
   * Always written (null when unknown); missing in older files.
   */
  title_vi?: string | null;
  /**
   * ISO 8601 time the item entered the library; missing in items added by older versions (never written as null).
   */
  added_at?: string | null;
}

/** recents.schema.json, with references to other schema files inlined. */
export const RecentsFileJsonSchema: z.core.JSONSchema.JSONSchema = {
  "$schema": "http://json-schema.org/draft-07/schema#",
  "$id": "https://twinlex.invalid/contracts/recents.schema.json",
  "title": "RecentsFile",
  "description": "`recents.json` in the app's data directory: the library. Written and read only by Rust (`recents.rs`); the web UI gets `RecentView` items over IPC. Each item is read on its own: an item this version cannot read is kept verbatim and written back, so items may carry unknown keys.",
  "type": "array",
  "items": {
    "$ref": "#/definitions/RecentEntry"
  },
  "definitions": {
    "RecentEntry": {
      "type": "object",
      "required": [
        "pdf",
        "out_dir",
        "date",
        "status",
        "opened_at"
      ],
      "properties": {
        "pdf": {
          "description": "Absolute path of the original PDF.",
          "type": "string"
        },
        "out_dir": {
          "description": "Absolute path of the translation directory.",
          "type": "string"
        },
        "date": {
          "description": "ISO 8601 date of the translation.",
          "type": "string"
        },
        "total_pages": {
          "description": "Always written (null when unknown); read as optional.",
          "type": [
            "integer",
            "null"
          ],
          "minimum": 0,
          "maximum": 4294967295
        },
        "model": {
          "description": "Always written (null when unknown); read as optional.",
          "type": [
            "string",
            "null"
          ]
        },
        "pages": {
          "description": "Always written: translated pages as a `--pages` string, null for the whole document; read as optional.",
          "type": [
            "string",
            "null"
          ]
        },
        "status": {
          "$ref": "#/definitions/RecentStatus"
        },
        "opened_at": {
          "description": "ISO 8601 time of the last opening; the library is sorted by it.",
          "type": "string"
        },
        "last_page": {
          "description": "Always written (null when never read); missing in older files. 1-based page being read, set only by `set_last_page`.",
          "type": [
            "integer",
            "null"
          ],
          "minimum": 0,
          "maximum": 4294967295
        },
        "last_read_at": {
          "description": "Always written (null when never read); missing in older files.",
          "type": [
            "string",
            "null"
          ]
        },
        "title": {
          "description": "Always written (null when unknown); missing in older files. Title from `result.json`, cleaned and cut to 300 characters.",
          "type": [
            "string",
            "null"
          ]
        },
        "title_vi": {
          "description": "Always written (null when unknown); missing in older files.",
          "type": [
            "string",
            "null"
          ]
        },
        "added_at": {
          "description": "ISO 8601 time the item entered the library; missing in items added by older versions (never written as null).",
          "type": [
            "string",
            "null"
          ]
        }
      }
    },
    "RecentStatus": {
      "description": "`new`: opened but never translated; `needs_retranslate`: `result.json` is not in the core's current format.",
      "type": "string",
      "enum": [
        "new",
        "ok",
        "error",
        "needs_retranslate"
      ]
    }
  }
};

export const RecentsFileSchema = z.fromJSONSchema(RecentsFileJsonSchema) as z.ZodType<RecentsFile>;
