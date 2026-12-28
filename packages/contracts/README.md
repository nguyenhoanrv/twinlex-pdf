# @twinlex/contracts

JSON Schema (draft-07) of every file and stream shared by the core (Python), the desktop shell (Rust) and the web UI
(TS), and the types generated from it. The schemas describe shapes only: each reader keeps its own handling of bad data
(Rust refuses app files with unknown keys, the web UI repairs field by field, the core drops item by item). What each
file means for a user (when it is written, how it is used) is in [docs/file-formats.md](../../docs/file-formats.md).

| Schema | Contract | Written by → read by |
|---|---|---|
| `result.schema.json` | `<out>/result.json`, also the `done` event's `result` | core → core, Rust, UI |
| `paragraphs.schema.json` | `<out>/paragraphs.json` | core → core, Rust (pass-through), UI |
| `overrides.schema.json` | `<out>/overrides.json` | app (Rust) → Rust, UI, core |
| `notes.schema.json` | `<out>/notes.json` | app (Rust) → Rust, UI, core (`annotate`) |
| `chat.schema.json` | `<out>/chat.json` (version 2: an answer may carry its `scope` and `citations`; Rust upgrades version 1 on read) | app (Rust) → Rust, UI |
| `runs.schema.json` | one line of `<out>/runs.jsonl` | core → Rust |
| `review.schema.json` | one line of `<out>/review.jsonl` | core → core, Rust |
| `translations.schema.json` | `<out>/translations.json` | core → core, Rust |
| `glossary-user-applied.schema.json` | `<out>/glossary-user.applied.json` | core → core, Rust |
| `progress-event.schema.json` | one stdout line of `translate --progress-json` | core → Rust → UI |
| `assist-request.schema.json` | one stdin line of `assist --stdio` | Rust → core |
| `assist-event.schema.json` | one stdout line of `assist --stdio`: `ready`, a session error, or an AG-UI event in an `{id, event}` envelope | core → Rust → UI (Rust adds its own `RUN_ERROR` lines) |
| `model-catalog.schema.json` | the stdout line of `twinlex catalog` | core → Rust → UI |
| `recents.schema.json` | `recents.json` (the library, app data directory) | Rust → Rust |

## Conventions

- `properties` are listed in the order the writer emits the keys (except `result.json`, whose order depends on the
  run's path, and `recents.json`, which Rust writes with sorted keys).
- A closed object (`additionalProperties: false`) is one Rust reads with `deny_unknown_fields` (the files the app
  writes). An open object has no `additionalProperties` keyword at all: an explicit `true` makes typify drop the
  `#[serde(tag = "type")]` of the unions. A map is `additionalProperties: {schema}`.
- `required` mirrors the strictest typed reader: for a type Rust reads into a struct, exactly its non-`Option` fields;
  otherwise the keys written since the format exists. Each property's description says whether it is always written
  (maybe null) or may be absent.
- Integers carry `minimum` (and `maximum: 4294967295` where Rust has `u32`); 4-number boxes are arrays with
  `minItems == maxItems == 4`.
- Unions keyed by `type` are `oneOf` of inline objects with `const` types and `discriminator: {propertyName: "type"}`.
- Another schema file is referenced by file name (`"$ref": "result.schema.json"`); `scripts/gen.mjs` inlines it.

## Commands

```bash
npm run gen --workspace @twinlex/contracts             # regenerate Python, Rust and TS types (commit the result)
npm run gen --workspace @twinlex/contracts -- --check  # what CI runs: exit 1 with a diff when they are stale
npm run make-corpus --workspace @twinlex/contracts     # rewrite corpus/ and corpus-invalid/ (see corpus/README.md)
npm test --workspace @twinlex/contracts                # corpus against the schemas, zod against ajv, golden keys, fixtures
```

`gen` needs node, uv (group `codegen` of the root `pyproject.toml`) and rustup/cargo: it installs the pinned
cargo-typify into `.tools/` and the pinned rustfmt toolchain on first use. Outputs:
`packages/core/src/twinlex/contracts/`, `apps/desktop/src-tauri/src/contracts/`, `gen/ts/`.

`fixtures/` holds the cases shared by the app's vitest and the core's pytest (`pending-changes-cases.json`,
`term-match-cases.json` for the rule that decides whether a text contains a glossary term, and
`override-guard-cases.json` written by `apps/desktop/scripts/gen-override-guard-cases.py`).
