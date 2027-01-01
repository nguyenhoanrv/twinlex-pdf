# @twinlex/contracts

JSON Schema (draft-07) of every file and stream shared by the core (Python) and the app (Rust),
and the types generated from it. The schemas describe shapes only: each reader keeps its own handling of bad data
(the app refuses its files with unknown keys, the core drops item by item). What each
file means for a user (when it is written, how it is used) is in [docs/file-formats.md](../../docs/file-formats.md).

| Schema | Contract | Written by → read by |
|---|---|---|
| `result.schema.json` | `<out>/result.json`, also the `done` event's `result` | core → core, app |
| `paragraphs.schema.json` | `<out>/paragraphs.json` | core → core, app |
| `overrides.schema.json` | `<out>/overrides.json` | app → app, core |
| `notes.schema.json` | `<out>/notes.json` | app → app, core (`annotate`) |
| `chat.schema.json` | `<out>/chat.json` (version 2: an answer may carry its `scope` and `citations`; Rust upgrades version 1 on read) | app → app |
| `runs.schema.json` | one line of `<out>/runs.jsonl` | core → app |
| `review.schema.json` | one line of `<out>/review.jsonl` | core → core, app |
| `translations.schema.json` | `<out>/translations.json` | core → core, app |
| `glossary-user-applied.schema.json` | `<out>/glossary-user.applied.json` | core → core, app |
| `progress-event.schema.json` | one stdout line of `translate --progress-json` | core → app |
| `assist-request.schema.json` | one stdin line of `assist --stdio` | app → core |
| `assist-event.schema.json` | one stdout line of `assist --stdio`: `ready`, a session error, or an AG-UI event in an `{id, event}` envelope | core → app (Rust adds its own `RUN_ERROR` lines) |
| `model-catalog.schema.json` | the stdout line of `twinlex catalog` | core → app |
| `recents.schema.json` | `recents.json` (the library, app data directory) | app → app |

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
npm run gen --workspace @twinlex/contracts             # regenerate the Python and Rust types (commit the result)
npm run gen --workspace @twinlex/contracts -- --check  # what CI runs: exit 1 with a diff when they are stale
npm run make-corpus --workspace @twinlex/contracts     # rewrite corpus/ and corpus-invalid/ (see corpus/README.md)
npm test --workspace @twinlex/contracts                # corpus against the schemas, golden keys, fixtures; then the tests of rust/
```

`gen` needs node, uv (group `codegen` of the root `pyproject.toml`) and rustup/cargo: it installs the pinned
cargo-typify into `.tools/` and the pinned rustfmt toolchain on first use. Outputs:
`packages/core/src/twinlex/contracts/` and `packages/contracts/rust/src/generated/`.

`rust/` is the crate `twinlex-contracts`: the generated types, and the text rules the app and the engine must apply the same way
(`cjk`, `term_match`). `packages/desktop-core` (re-exported as `desktop_core::contracts`) and `packages/engine` both use it.

`fixtures/` holds the cases that the tests of the app and of the core both run, for rules that each has in its own language:
`pending-changes-cases.json`, `term-match-cases.json` (does a text contain a glossary term), `source-lang-cases.json` (English or
Japanese) and `override-guard-cases.json` (may an edit be saved), which `scripts/gen-override-guard-cases.py` writes from the core's own
answers. `fold-cases.json` (search with and without accents) is read by the app only.
