// Every corpus file against its schema (ajv, draft-07), and the generated zod validators against ajv on the same files.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { describe, it } from "node:test";
import { corpusOf, makeAjv, PKG, ROOT, rel, schemaFiles, valuesOf } from "./helpers.mjs";

const ajv = makeAjv();
const schemas = schemaFiles();
const validatorOf = (schema) => ajv.getSchema(schema.$id);
const problems = (validate) => ajv.errorsText(validate.errors, { separator: "; " });

describe("schemas", () => {
  for (const { file, stem, schema } of schemas) {
    it(`${file} is a titled draft-07 schema with its own $id`, () => {
      assert.equal(schema.$schema, "http://json-schema.org/draft-07/schema#");
      assert.equal(schema.$id, `https://twinlex.invalid/contracts/${file}`);
      assert.ok(schema.title, "title names the generated root type");
      assert.ok(validatorOf(schema), `ajv compiles ${file}`);
    });
    it(`${stem} has valid and invalid corpus files`, () => {
      const { valid, invalid } = corpusOf(stem);
      assert.ok(valid.length > 0, `no file in corpus/${stem}`);
      assert.ok(invalid.length > 0, `no file in corpus-invalid/${stem}`);
    });
  }
});

describe("corpus", () => {
  for (const { stem, schema } of schemas) {
    const validate = validatorOf(schema);
    const { valid, readable, invalid } = corpusOf(stem);
    for (const file of valid) {
      it(`${rel(file)} passes`, () => {
        for (const [i, v] of valuesOf(file).entries()) {
          assert.ok(!v.broken, `line ${i + 1} is not JSON`);
          assert.ok(validate(v.value), `value ${i + 1}: ${problems(validate)}`);
        }
      });
    }
    for (const file of readable) {
      // These files exercise the readers' rescue rules, so they must really be outside the schema.
      it(`${rel(file)} has a value outside the schema`, () => {
        assert.ok(valuesOf(file).some((v) => v.broken || !validate(v.value)));
      });
    }
    for (const file of invalid) {
      it(`${rel(file)} fails`, () => {
        for (const [i, v] of valuesOf(file).entries()) assert.ok(v.broken || !validate(v.value), `value ${i + 1} passes`);
      });
    }
  }
});

describe("generated zod validators agree with ajv", () => {
  assert.ok(process.features.typescript, "this test imports the generated .ts files: Node with type stripping (22.18+) is needed");
  for (const { stem, schema } of schemas) {
    it(stem, async () => {
      const mod = await import(path.join(PKG, "gen/ts", `${stem}.ts`));
      const zodSchema = mod[`${schema.title}Schema`];
      assert.ok(zodSchema, `gen/ts/${stem}.ts exports ${schema.title}Schema`);
      const validate = validatorOf(schema);
      const { valid, readable, invalid } = corpusOf(stem);
      for (const file of [...valid, ...readable, ...invalid]) {
        for (const [i, v] of valuesOf(file).entries()) {
          if (v.broken) continue;
          const expected = validate(v.value);
          const parsed = zodSchema.safeParse(v.value);
          assert.equal(
            parsed.success,
            expected,
            `${rel(file)} value ${i + 1}: ajv ${expected}, zod ${parsed.success} ${parsed.error?.message ?? ""}`,
          );
        }
      }
    });
  }
});

describe("definitions shared between schemas", () => {
  it("have the same shape wherever they appear (descriptions may differ)", () => {
    const strip = (node) =>
      Array.isArray(node)
        ? node.map(strip)
        : node && typeof node === "object"
          ? Object.fromEntries(
              Object.entries(node)
                .filter(([k]) => k !== "description")
                .map(([k, v]) => [k, strip(v)]),
            )
          : node;
    const seen = new Map();
    for (const { file, schema } of schemas) {
      for (const [name, def] of Object.entries(schema.definitions ?? {})) {
        const shape = strip(def);
        if (seen.has(name)) assert.deepEqual(shape, seen.get(name).shape, `${name} in ${file} differs from ${seen.get(name).file}`);
        else seen.set(name, { file, shape });
      }
    }
  });
});

describe("make-corpus", () => {
  it("the committed corpus is what scripts/make-corpus.py writes", () => {
    const proc = spawnSync("uv", ["run", "--frozen", "--project", ROOT, "python", path.join(PKG, "scripts/make-corpus.py"), "--check"], {
      encoding: "utf8",
    });
    assert.equal(proc.error, undefined, `cannot run uv: ${proc.error?.message}`);
    assert.equal(proc.status, 0, proc.stderr);
  });
});
