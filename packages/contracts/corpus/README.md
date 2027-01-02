# Corpus

Synthetic files for every contract, written by `scripts/make-corpus.py` (do not edit by hand; `--check` and the tests
fail when the files differ from the script). No real document, path or user data: paths are under `/data/papers/`.
Each file is formatted like its writer formats it (see the script's docstring).

| Directory | Meaning | Tested by `packages/contracts` |
|---|---|---|
| `corpus/<schema>/*` | Current format, and older formats the schema still accepts | every value passes the schema |
| `corpus/<schema>/readable/*` | Older or partly broken files the readers still open with their own rescue rules | at least one value (or line) fails the schema |
| `../corpus-invalid/<schema>/*` | Shapes no writer produces | every value fails the schema |

`.jsonl` files hold one value per line (`runs`, `review`, `progress-event`, `assist-request`, `assist-event`).

## What each reader does with `readable/` and `corpus-invalid/`

Read from the current code; the stage that moves a reader onto the generated types must keep it.

| File | Rust (`packages/desktop-core`) | Core (`packages/engine`) |
|---|---|---|
| `notes/readable/v1.json` | refuses the file (`color` missing; `version` must be 2) | `annotate` refuses the file (version) |
| `notes/readable/one-broken-item.json` (`text` is a number) | refuses the file | draws it (does not read `text`) |
| `corpus-invalid/notes/*` | refuses the file (serde; `offset < -1` only by `check_items`, the generated type is `i64`) | skips the item for a bad color or page (with a reason), drops boxes that are not 4 numbers, ignores unknown keys; refuses the file unless `version` is the number 2 |
| `chat/readable/one-broken-item.json` (role `system`) | refuses the file | does not read chat |
| `corpus-invalid/chat/*` | refuses the file | — |
| `chat.json` version 1 (no corpus file: it passes the schema; sample in `packages/desktop-core/tests/fixtures/sidecar-versions/chat.v1.json`) | upgrades it in memory to version 2 (no new field), never rewrites it on read | — |
| `overrides/readable/one-broken-item.json` (no `translation`) | refuses the file | rejects that item (`override_rejected`), applies the others |
| `corpus-invalid/overrides/*` | refuses the file | unknown key and missing `src_text` ignored (applied), `items` array read as no overrides, `version` not checked |
| `recents/readable/one-unknown-status.json` | keeps that item verbatim, shows the others | — |
| `corpus-invalid/recents/*` | not an array: starts empty; a bad item: kept verbatim | — |
| `result/readable/no-status.json` | directory shown as "translate again" | not a good translation (`result_ok` false) |
| `paragraphs/readable/one-broken-record.json` (3-number `src_box`) | passes the JSON through (checks only `version`, `paragraphs`) | `annotate` skips boxes that are not 4 numbers |
| `runs/readable/one-broken-line.jsonl` | skips the broken and the unknown-kind line | append only, never read |
| `review/readable/older-and-broken.jsonl` | skips lines without `run_id`/`source_key` and broken lines | `prune_review_log` drops them |
| `translations/readable/one-broken-item.json` | drops that item | drops that item |
| `glossary-user-applied/readable/one-broken-item.json` | drops that item | drops that item |
| `corpus-invalid/assist-event/*` (old `delta` line, event without `type`, event without `id`) | forwards the line; it ends no question (only an `id` with `event.type` `RUN_FINISHED`/`RUN_ERROR` does) | never reads it; its own lines pass `ag_ui.core` |
