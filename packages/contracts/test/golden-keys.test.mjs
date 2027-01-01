// The recorded runs of the engine (packages/engine/tests/runs/golden) hold what it wrote, with run-dependent values normalized to
// "<str>", "<float>"... so they cannot be type-checked, but their keys are the real ones: every key must be declared in the schema,
// and the keys of an object must come in the order of the schema's `properties` (the order the writer uses), except in
// `result.json`, whose key order depends on the path the run took (see its schema).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { listFiles, ROOT, schemaFiles } from "./helpers.mjs";

const byId = new Map(schemaFiles().map(({ schema }) => [schema.$id, schema]));
/** Definitions whose writer has no fixed key order. */
const ANY_ORDER = new Set(["TranslateResult"]);
const schemaNamed = (stem) => schemaFiles().find((s) => s.stem === stem).schema;

/** Part of a recorded run -> schema stem. `.jsonl` files and the event stream are stored as JSON arrays of lines. */
const GOLDEN = {
  "result.json": { stem: "result" },
  "paragraphs.json": { stem: "paragraphs" },
  "translations.json": { stem: "translations" },
  "glossary-user.applied.json": { stem: "glossary-user-applied" },
  "runs.jsonl": { stem: "runs", lines: true },
  "review.jsonl": { stem: "review", lines: true },
  events: { stem: "progress-event", lines: true },
};

function resolve(schema, root) {
  while (schema.$ref) {
    if (schema.$ref.startsWith("#/definitions/")) schema = root.definitions[schema.$ref.slice("#/definitions/".length)];
    else {
      root = byId.get(new URL(schema.$ref, root.$id).href);
      schema = root;
    }
  }
  return { schema, root };
}

/** The branch of a union a value belongs to, by its `type` or `status` key. */
function branch(schema, root, value) {
  const branches = schema.oneOf ?? schema.anyOf;
  if (!branches) return { schema, root };
  for (const b of branches) {
    const r = resolve(b, root);
    const props = r.schema.properties ?? {};
    for (const key of ["type", "status"]) {
      const p = props[key];
      if (p && (p.const === value?.[key] || p.enum?.includes(value?.[key]))) return r;
    }
  }
  return null;
}

function check(value, schema, root, where, problems) {
  ({ schema, root } = resolve(schema, root));
  const picked = branch(schema, root, value);
  if (!picked) return problems.push(`${where}: no branch for ${JSON.stringify(value).slice(0, 80)}`);
  ({ schema, root } = picked);
  if (Array.isArray(value)) {
    if (schema.items) value.forEach((v, i) => check(v, schema.items, root, `${where}[${i}]`, problems));
    return;
  }
  if (!value || typeof value !== "object") return;
  const props = schema.properties ?? {};
  const order = Object.keys(props);
  let last = -1;
  for (const [key, v] of Object.entries(value)) {
    if (key in props) {
      const at = order.indexOf(key);
      if (at < last && !ANY_ORDER.has(schema.title))
        problems.push(`${where}.${key}: comes after ${order[last]}, the schema lists it before`);
      last = Math.max(last, at);
      check(v, props[key], root, `${where}.${key}`, problems);
    } else if (schema.additionalProperties && typeof schema.additionalProperties === "object") {
      check(v, schema.additionalProperties, root, `${where}.${key}`, problems);
    } else {
      problems.push(`${where}.${key}: key not in the schema`);
    }
  }
}

/** The parts of a recorded run: `==== <name>`, and below it the content. */
const partsOf = (file) =>
  readFileSync(file, "utf8")
    .split(/^==== /m)
    .slice(1)
    .map((part) => [part.slice(0, part.indexOf("\n")), part.slice(part.indexOf("\n") + 1)]);

describe("recorded runs use only the keys of the schemas, in their order", () => {
  const runs = listFiles(path.join(ROOT, "packages/engine/tests/runs/golden")).filter((f) => f.endsWith(".snap"));
  it("finds recorded runs", () => assert.ok(runs.length > 0));
  for (const file of runs) {
    it(path.relative(ROOT, file), () => {
      const parts = partsOf(file).filter(([name]) => name in GOLDEN);
      assert.equal(parts.length, Object.keys(GOLDEN).length, "every kind of file is there");
      const problems = [];
      for (const [name, text] of parts) {
        const { stem, lines } = GOLDEN[name];
        const schema = schemaNamed(stem);
        const data = JSON.parse(text);
        for (const [i, value] of (lines ? data : [data]).entries()) check(value, schema, schema, lines ? `${name}[${i}]` : name, problems);
      }
      assert.deepEqual(problems, []);
    });
  }
});
