// The shared test cases in fixtures/ (read by the tests of the app and of the core) use parts of two contracts: the
// paragraph records of `paragraphs.json` and the items of `overrides.json`. The cases only carry the keys they need, so
// they are checked against those definitions with `required` dropped: every key they use must exist with its type.
// override-guard-cases.json holds guard inputs and outputs (strings), no contract shape.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import Ajv from "ajv";
import { PKG, schemaFiles } from "./helpers.mjs";

const fixture = (name) => JSON.parse(readFileSync(path.join(PKG, "fixtures", name), "utf8"));
const schemaOf = (stem) => schemaFiles().find((s) => s.stem === stem).schema;

/** Validator of one definition of a schema, every key optional, unknown keys refused. */
function partial(stem, name) {
  const { definitions } = schemaOf(stem);
  const { required: _r, ...def } = definitions[name];
  const ajv = new Ajv({ strict: true, allErrors: true, allowUnionTypes: true });
  const validate = ajv.compile({ ...def, additionalProperties: false, definitions });
  return (value) => (validate(value) ? "" : ajv.errorsText(validate.errors));
}

describe("fixtures", () => {
  const pending = fixture("pending-changes-cases.json");
  it("pending-changes-cases.json records are paragraph records", () => {
    const check = partial("paragraphs", "ParagraphRecord");
    for (const r of pending.records) assert.equal(check(r), "", r.id);
  });
  it("pending-changes-cases.json overrides are overrides.json items", () => {
    const check = partial("overrides", "OverrideItem");
    for (const c of pending.cases)
      for (const [id, item] of Object.entries(c.overrides ?? {})) assert.equal(check(item), "", `${c.name}: ${id}`);
  });
  it("override-guard-cases.json has the answers for every case", () => {
    const guard = fixture("override-guard-cases.json");
    assert.ok(guard.cases.length > 50);
    for (const c of guard.cases) assert.deepEqual(Object.keys(c), ["what", "source", "text", "raw", "stripped", "strip"], c.what);
  });
});
