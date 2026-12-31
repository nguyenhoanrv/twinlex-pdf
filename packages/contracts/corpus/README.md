# Corpus

Synthetic files for every contract, written by `scripts/make-corpus.py` (do not edit by hand; `--check` and the tests
fail when the files differ from the script). No real document, path or user data: paths are under `/data/papers/`.
Each file is formatted like its writer formats it (see the script's docstring).

| Directory | Meaning | Tested by `packages/contracts` |
|---|---|---|
| `corpus/<schema>/*` | Current format, and older formats the schema still accepts | every value passes the schema; the generated zod validator agrees |
| `corpus/<schema>/readable/*` | Older or partly broken files the readers still open with their own rescue rules | at least one value (or line) fails the schema |
| `../corpus-invalid/<schema>/*` | Shapes no writer produces | every value fails the schema; the zod validator agrees |

`.jsonl` files hold one value per line (`runs`, `review`, `progress-event`, `assist-request`, `assist-event`).

## What each reader does with `readable/` and `corpus-invalid/`

Read from the current code; the stage that moves a reader onto the generated types must keep it.

| File | Rust (`packages/desktop-core`) | Web UI (`apps/desktop/src`) | Core (`packages/core`) |
|---|---|---|---|
| `notes/readable/v1.json` | refuses the file (`color` missing; `version` must be 2) | drops every highlight (no color; the version is not checked) | `annotate` refuses the file (version) |
| `notes/readable/one-broken-item.json` (`text` is a number) | refuses the file | repairs `text` to `""`, keeps the others | draws it (does not read `text`) |
| `corpus-invalid/notes/*` | refuses the file (serde; `offset < -1` only by `check_items`, the generated type is `i64`) | drops the item for a bad `id`, `side`, `page` or `color`; repairs the other fields; drops only a bad box; ignores unknown keys | skips the item for a bad color or page (with a reason), drops boxes that are not 4 numbers, ignores unknown keys; refuses the file unless `version` is the number 2 |
| `chat/readable/one-broken-item.json` (role `system`) | refuses the file | drops that message | does not read chat |
| `corpus-invalid/chat/*` | refuses the file | drops or repairs the message; drops a citation without a positive `n` or `page`, ignores its unknown keys (a stored excerpt is never kept), drops an unknown `scope` | — |
| `chat.json` version 1 (no corpus file: it passes the schema; sample in `packages/desktop-core/tests/fixtures/sidecar-versions/chat.v1.json`) | upgrades it in memory to version 2 (no new field), never rewrites it on read | reads it like version 2 (the version is not checked) | — |
| `overrides/readable/one-broken-item.json` (no `translation`) | refuses the file | drops that item | rejects that item (`override_rejected`), applies the others |
| `corpus-invalid/overrides/*` | refuses the file | unknown key ignored, missing `src_text` read as `""`, `items` array read as no items, `version` not checked | unknown key and missing `src_text` ignored (applied), `items` array read as no overrides, `version` not checked |
| `recents/readable/one-unknown-status.json` | keeps that item verbatim, shows the others | — (gets `RecentView` over IPC) | — |
| `corpus-invalid/recents/*` | not an array: starts empty; a bad item: kept verbatim | — | — |
| `result/readable/no-status.json` | directory shown as "translate again" | — | not a good translation (`result_ok` false) |
| `paragraphs/readable/one-broken-record.json` (3-number `src_box`) | passes the JSON through (checks only `version`, `paragraphs`) | drops that record | `annotate` skips boxes that are not 4 numbers |
| `runs/readable/one-broken-line.jsonl` | skips the broken and the unknown-kind line | — | append only, never read |
| `review/readable/older-and-broken.jsonl` | skips lines without `run_id`/`source_key` and broken lines | — | `prune_review_log` drops them |
| `translations/readable/one-broken-item.json` | drops that item | — | drops that item |
| `glossary-user-applied/readable/one-broken-item.json` | drops that item | — | drops that item |
| `corpus-invalid/assist-event/*` (old `delta` line, event without `type`, event without `id`) | forwards the line; it ends no question (only an `id` with `event.type` `RUN_FINISHED`/`RUN_ERROR` does) | without `id`: dropped; otherwise the question ends with a local `RUN_ERROR` code `protocol` (checked with `@ag-ui/core`) | never reads it; its own lines pass `ag_ui.core` |
