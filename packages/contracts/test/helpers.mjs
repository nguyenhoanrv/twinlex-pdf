// Shared by the tests of packages/contracts: schema loading, an ajv instance with every schema, corpus listing.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import Ajv from "ajv";

export const PKG = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const ROOT = path.resolve(PKG, "../..");
export const SCHEMA_DIR = path.join(PKG, "schema");

export const schemaFiles = () =>
  readdirSync(SCHEMA_DIR)
    .filter((f) => f.endsWith(".schema.json"))
    .sort()
    .map((file) => ({
      file,
      stem: file.slice(0, -".schema.json".length),
      schema: JSON.parse(readFileSync(path.join(SCHEMA_DIR, file), "utf8")),
    }));

/** ajv (draft-07) knowing every schema by its `$id`, so that `result.schema.json` references resolve. */
export function makeAjv() {
  // strict: unknown keywords and ignored keywords are errors; `discriminator` is the OpenAPI keyword the unions use
  // (it also makes ajv check that every branch of those unions has a `const` type).
  const ajv = new Ajv({ strict: true, allErrors: true, allowUnionTypes: true, discriminator: true });
  for (const { schema } of schemaFiles()) ajv.addSchema(schema);
  return ajv;
}

export function listFiles(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .sort()
    .flatMap((name) => {
      const p = path.join(dir, name);
      return statSync(p).isDirectory() ? listFiles(p) : [p];
    });
}

/**
 * The JSON values of a corpus file: one for `.json`; one per non-empty line for `.jsonl`, where a line that is not JSON
 * gives `{ broken: text }` (the readers skip such lines).
 */
export function valuesOf(file) {
  const text = readFileSync(file, "utf8");
  if (!file.endsWith(".jsonl")) return [{ value: JSON.parse(text) }];
  return text
    .split("\n")
    .filter((l) => l.trim())
    .map((line) => {
      try {
        return { value: JSON.parse(line) };
      } catch {
        return { broken: line };
      }
    });
}

/** Corpus files of one schema stem, split into the three groups described in scripts/make-corpus.py. */
export function corpusOf(stem) {
  const valid = listFiles(path.join(PKG, "corpus", stem));
  return {
    valid: valid.filter((f) => !f.includes(`${path.sep}readable${path.sep}`)),
    readable: valid.filter((f) => f.includes(`${path.sep}readable${path.sep}`)),
    invalid: listFiles(path.join(PKG, "corpus-invalid", stem)),
  };
}

export const rel = (p) => path.relative(PKG, p);
