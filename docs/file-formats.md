# File formats

What a translation writes into its output directory (`<name>-vi/` by default, or `--out`), and the streams the core
speaks. The **shape** of every JSON file and stream is owned by a JSON Schema in
[`packages/contracts/schema/`](../packages/contracts/schema/); types for Python and Rust are generated from
those schemas (see [packages/contracts/README.md](../packages/contracts/README.md)). This page keeps only what a schema
cannot say: who writes each file, when, and what it means.

## Output directory

`<name>` is the PDF's file name without `.pdf`.

| File | Written by | Schema | Meaning |
|---|---|---|---|
| `<name>.vi.mono.pdf` | core | | The Vietnamese PDF |
| `<name>.glossary.csv`, `<name>.glossary.report.json` | core (pass 0) | | The glossary used, and the reasons for its choices. Pass 0 reuses them when the PDF, pages, domain table, models and version match |
| `<name>.glossary.effective.csv` | core | | Only when `glossary-user.csv` has terms: that file merged over pass 0's table, used as the run's glossary |
| `result.json` | core | [`result.schema.json`](../packages/contracts/schema/result.schema.json) | The outcome of the last run; see [below](#resultjson) |
| `run.log` | core | | Human-readable log of the run, keys redacted |
| `runs.jsonl` | core | [`runs.schema.json`](../packages/contracts/schema/runs.schema.json) (one line) | The run ledger; see [below](#runsjsonl) |
| `review.jsonl` | core (proxy) | [`review.schema.json`](../packages/contracts/schema/review.schema.json) (one line) | The review-pass log; see [below](#reviewjsonl) |
| `.resume.json` | core | | Partial work of an unfinished run; see [resuming](translation-runs.md#resuming-after-a-failure-or-a-cancel) |
| `last-run.json` | core | [`result.schema.json`](../packages/contracts/schema/result.schema.json) | The `result.json` of a run that failed or was cancelled while a good translation already exists (retranslation, rebuild, append), so it does not hide that translation |
| `<name>.ocr.pdf` | core | | Only with scans: a copy whose pages are level and have invisible text, which the translation is made from. The Rust engine reads only the pages it translates, and only once: `--rebuild` and `--append` use this layer again |
| `<name>.vision.pdf` | core | | Only with image-only pages: the original PDF plus the invisible text layer the OCR read, used by pass 0 and for debugging |
| `imagepage-cache.json` | core | | Only with image-only pages or labels in figures: the translation of each such page and of each figure, also of figures on pages with text, so changing how they are drawn and translating again calls no LLM. Pages and figures with a hand edit are not kept here |
| `imagepage-debug/` | Python core | | Layout debug images, only with `TWINLEX_DEBUG_IMAGEPAGE=1` |
| `paragraphs.json` | core | [`paragraphs.schema.json`](../packages/contracts/schema/paragraphs.schema.json) | The paragraph map; see [below](#paragraphsjson) |
| `translations.json` | core (proxy) | [`translations.schema.json`](../packages/contracts/schema/translations.schema.json) | The translation memory; see [below](#translationsjson) |
| `glossary-user.applied.json` | core | [`glossary-user-applied.schema.json`](../packages/contracts/schema/glossary-user-applied.schema.json) | Snapshot of `glossary-user.csv` at the last successful run, so the next rebuild knows which terms changed. An append leaves it unchanged |
| `overrides.json` | app | [`overrides.schema.json`](../packages/contracts/schema/overrides.schema.json) | Paragraphs edited by hand; see [below](#overridesjson) |
| `glossary-user.csv` | app | (CSV, no schema) | Terms edited by the user (`source,target,tgt_lng`), merged over pass 0's table on every run into `<name>.glossary.effective.csv` |
| `notes.json` | app | [`notes.schema.json`](../packages/contracts/schema/notes.schema.json) | Highlights and notes. Version 2: every highlight has a required `color` (`yellow`, `blue`, `red`, `green`) |
| `chat.json` | app | [`chat.schema.json`](../packages/contracts/schema/chat.schema.json) | Chat history of the reading assistant |
| `book-index/` | core | (own format, no schema) | Whole-book search index, built the first time the user asks about the whole book; see [below](#book-index) |

`paragraphs.json`, `translations.json`, `overrides.json`, `glossary-user.csv`, `notes.json` and `chat.json` serve
interactive reading: the reader app uses them, the command line does not need them. Notes and chat are not inside the
PDF, so rebuilding does not lose them. The app writes its files only through `packages/desktop-core/src/sidecar_files.rs`; see
[apps/desktop/README.md](../apps/desktop/README.md#security).

### `result.json`

Overwritten by every run, including rebuild and append, except that a failed or cancelled run goes to `last-run.json`
when a good translation already exists. A failed run therefore leaves no cost here; `runs.jsonl` keeps it.

- Version, `status` (`ok`, `cancelled` or `error`), the pages translated, the time of each stage, tokens and money (USD)
  of each pass, statistics.
- `source_lang` (`en` or `ja`): the source language the core used, detected or chosen. Missing in old versions, where it
  means `en`.
- `run_id` (the run that produced it) and `run_ids` (the runs that still contribute to the current translation: a
  normal translation resets the list, append and rebuild add to it; used to filter `review.jsonl`).
- `title` and `title_vi` (the document title): the first consecutive paragraphs that BabelDOC labels `title` on page 1,
  and their own translation. Without them, `title` is the PDF metadata title if it differs from the file name and
  `title_vi` is `null`; without that either, both are `null`. No extra LLM call.
- `proxy_stats` counts `reviewed` and `rejected` per request (batch), `changed`, `reviewed_items`, `changed_items` per
  paragraph, and `resume` is the number of paragraphs taken back from the unfinished part. `reference` (reference
  entries kept as they are), `placeholder_retries` (paragraphs asked again because a formula was missing),
  `number_retries` (paragraphs asked again because a number differed from the source; only when the review pass is off),
  `number_fixed` (of those, the ones whose new translation was taken) and `truncated` (answers thrown away because the
  model cut them at its length limit) appear only when they are not zero.
- With image-only pages: `image_mode`, `image_pages` (page numbers from 1), `layout_warnings` (translated text that had
  to shrink by more than 70%, left its frame or overlaps another block), `image_unchanged` (blocks left in English,
  usually proper names) and the times `vision_s`, `render_s`. `unread_pages` (Rust engine): pages that are pictures and
  were not read, for example with `--ocr skip`, so they stay as they are. The app names them under "Cần kiểm tra". A picture that
  was read and has no text is not among them.
- `paragraph_map` and `paragraph_count`; a failure to build the paragraph map is only a warning
  (`paragraph_map_error`).
- `override_rejected`: hand edits the core refused, with the reason. Also edits whose paragraph was not found again with
  certainty after a page was read anew; they stay in `overrides.json`, and the reason names the page.
- `figures`: the report of [figure labels](cli.md#--no-figure-labels).
- Rebuild adds `rebuild`, `rebuilt_pages`, `first_run` and more `proxy_stats` counters
  ([`--rebuild`](cli.md#--rebuild)); a book adds `segments`, `source_sha256`, `book_rev`, `appended`
  ([long books](translation-runs.md#long-books-translated-in-parts)), and `retranslated` and `retranslate_mode` after
  [translating pages again](translation-runs.md#translating-pages-again).

- `billing` (`api` or `plan`, also per pass): who paid. `models`: every model that worked on the translation, when another one
  finished it after the calls of the first failed. `error_code`: which failure of model calls ended the run (`auth`, `plan_limit`,
  `billing`, `gateway`, `network`, `rate_limit`, `internal`, `bad_request`), or `asset_download`; see
  [resuming](translation-runs.md#resuming-after-a-failure-or-a-cancel).

Money is what OpenRouter, or a self-chosen server that reports a price, billed for each call, otherwise it is worked out from the prices in
the model gateway's catalog. It is `null` for a model with no price there, and for a pass paid by a plan. The key order differs between run paths (the schema's description lists
the exceptions).

### `runs.jsonl`

Every translation, append or rebuild writes exactly one line when it ends, including when it fails or is cancelled.
The file is only appended to, never deleted or rewritten. A run refused at the input check (rebuild with no
translation yet, appending pages already translated) writes nothing. Written by
`packages/core/src/twinlex/runs.py`.

Each line: `run_id`, `source_lang` (`en` or `ja`; old lines without the key are `en`), `kind` (`translate`, `append`,
`rebuild`), `status` (`ok`, `error`, `cancelled`), `started_at`, `finished_at`, `model`, `review_model` (`null` when
review is off), `pages` (the pages of the run, for example `"3-4"`), `page_count`, `chars` (characters of the text layer
of those pages), `usage` per pass `glossary`, `draft`, `review` (`prompt_tokens`, `completion_tokens`, `calls`,
`cost_usd`, `billing`), `cost_usd` (`null` when a pass had an unknown price or was paid by a plan), `billing` (`plan` when some pass was
paid by a plan; old lines without the key are `api`), `timing` (`ocr_s`, `glossary_s`, `translate_s`,
`map_s` always present, `null` when that step did not run, plus the other measured steps), `reviewed_items`,
`changed_items`, and `download_s` only when the run first downloaded files it needs (seconds, left out of the time estimates). The
app's Statistics screen reads it.

### `review.jsonl`

One review-pass event per line; every line has `run_id`. `status` is:

- `changed`: the reviewed version, or the verbatim text of a reference entry, was used (`source_key`, `draft`, `final`;
  `reason` when it is a reference kept verbatim);
- `rejected`: the guard refused the reviewed version and the draft was used (`source_key`, `reason`, `draft`,
  `edited`);
- `items`: the per-paragraph outcome of one batch.

`source_key` links the line to a paragraph of `paragraphs.json`. A normal translation deletes the file at the start of
the run; append and rebuild (whole or per page) add lines to the old log, so the app filters by the `run_ids` of
`result.json` to see only the lines of the open translation.

### `paragraphs.json`

The paragraph map. Each paragraph has:

- `id`, `page`, `kind` (`body`, `toc`, `image`);
- `layout_label`: BabelDOC's layout label, such as `title` or `text`; `null` for contents paragraphs, image pages, or
  when BabelDOC gives no label;
- `src_box` and `dst_boxes` (0..1, origin top left). `src_box` is on the original PDF the app shows, including a slanted
  scan straightened during OCR; `dst_boxes` are on the translation;
- `src_text`, `dst_text`;
- `source_key`, and `src_raw`, `dst_raw`: the text the proxy received and the raw translation, still with the
  placeholders `{vN}` and `<style>` tags.

It also carries `book_rev` for [long books](translation-runs.md#long-books-translated-in-parts). Rust accepts this file up
to 64 MB (8 MB for the others).

#### How the paragraph map is built

It comes from the same BabelDOC run that translates (`babeldoc_tap.py`), through a temporary folder `.map-work` in the
output directory that is deleted at the end:

- `translate_tracking.json`, written by BabelDOC: what each paragraph sent to the translator and got back;
- `source-paragraphs.jsonl`: source box, text and layout label of each paragraph. After the translated PDF is saved,
  the pages are parsed again a few at a time, up to the translation stage, with the layout the model already found.
  BabelDOC writes the paragraphs of each parse to a file (its "stage capture"), from which these lines are made.

`dst_boxes` is where the characters of the translation are in the finished PDF (`drawn_text.py`); a paragraph that is not
found there keeps its source box. For BERT (16 pages) the map adds about 2 s, measured on 2026-12-24.

### `translations.json`

The translation memory: source text the proxy received (key `source_key`) → final translation after review, with the
model that translated it and the source language. It is written to a temporary file during the run and replaces
`translations.json` only when the run succeeds, so a cancel or a failure midway does not lose the old memory.

The Rust engine also writes `glossary_sha256`, the hash of the glossary table the translations were made with. A later
run with the same model and the same table answers from the memory and calls no model; with another table it does not.
What an unfinished run has paid for (`.resume.json`) is asked first, because it is newer. Turning the review on for a
translation that is there reviews nothing, as with the Python core: only paragraphs that are translated again are
reviewed.

### `overrides.json`

Paragraphs the user edited: `{"version": 1, "items": {paragraph id: {"source_key", "src_text", "translation"}}}`.

- Applied on every run. When there are edits, BabelDOC's cache (which cannot see them) is bypassed and the translation
  memory of the same model replaces it; with another model, the other paragraphs are translated again with the new
  model.
- Placeholders and numbers must stay exactly as in the source text; otherwise the edit is refused with a reason
  (`override_rejected` in `result.json`).
- Keyed by source text, so paragraphs with identical source text (repeated captions or footers) change together.

### `book-index/`

The search index of the whole book, written by the engine (`packages/engine/src/book/store.rs`) the first time the reading
assistant is asked about the whole book; the Python core (`book_index.py`) reads and writes the same folder. The app never
reads it, so it has no schema in `packages/contracts`; its own `format_version` guards it instead. Rebuilds and appends swap files only, so the folder
survives them; deleting it only means the next whole-book question builds it again.

- `current.json`: `{"format_version": 1, "dir": "<version folder>"}`, replaced atomically when a new version is
  written. Older version folders and `.tmp-*` leftovers of a killed process are removed at the next write.
- `<model>-f<format>-<sha8>-r<book_rev>-<id>/`, one folder per version:
  - `chunks.json`: `[{"id", "page" (1-based), "box", "text", "source"}]`. `box` is `[x0, y0, x1, y1]` in 0..1 of the
    unrotated CropBox, top-left origin, the same frame as `src_box` in `paragraphs.json`. `source` is `pdf` (the
    original PDF's text layer) or `ocr` (the `src_text` of translated paragraphs on a page without a text layer).
  - `vectors.npy`: one float16 embedding per chunk, same order, loaded without pickle.
  - `meta.json`: `format_version`, `model` (embedding model id), `source_sha256` (of the original PDF),
    `page_count`, `book_rev` (of `result.json` when written), `skipped_pages` (no text layer and not translated yet),
    `ocr_pages`, `chunk_count`, `created_at`.

An index with another `format_version` or `model`, or one that cannot be read, is ignored and built again; so is one whose
`source_sha256` is not that of the book translated now (another edition under the same name). Scanned pages translated since are
added without embedding the rest again.

## Versions and compatibility

An app update replaces the program but never touches the files next to a translation, so a new app must read what older apps wrote.

- Each versioned file (`notes.json`, `chat.json`, `overrides.json`, `paragraphs.json`, `translations.json`, `result.json`) carries a `version`.
- **Older file:** the app upgrades it in memory on read, one step at a time (`SidecarJson::upgrade` in `packages/desktop-core/src/sidecar_files.rs`). Reading never writes; the file is rewritten at the current version only when the user saves.
- **Newer file** (written by a newer app): refused with "created by a newer Twinlex PDF, please update", and never overwritten.
- Raise a version only for a change that breaks reading the old shape (rename, retype, new required field with no sensible default). A new field with a default needs no new version.
- Released versions so far: `notes.json` 1 → 2 (adds `color`, upgraded as `yellow`); `chat.json` 1 → 2 (answers may carry `scope` and
  `citations`, a list of `{n, page, paragraph_id?, translated, box?}` where `n` and `page` start at 1 and `box` is the cited excerpt on
  the original page in the `src_box` frame of `paragraphs.json`, so a citation of a page translated later still finds its paragraph;
  `box` was added without a new version since it is optional; a version 1 file is read unchanged);
  every other file is still at 1.

Checklist when raising a version: add the `upgrade` step for the old version, add a sample file of the old version to `packages/desktop-core/tests/fixtures/sidecar-versions/` (`<name>.v<N>.json`), raise `VERSION`, update the schema and the corpus. The test `every_released_version_of_each_sidecar_file_loads` fails when a sample is missing.

## Outside the output directory

| File or stream | Schema | Meaning |
|---|---|---|
| `recents.json` (the app's data directory) | [`recents.schema.json`](../packages/contracts/schema/recents.schema.json) | The library. Written and read only by Rust (`packages/desktop-core/src/recents.rs`); no limit on the number of items |
| `secrets/model.env`, `secrets/accounts.json` (the app's config directory; local data on Windows) | | The app's keys and account tokens; see [reader-app.md](reader-app.md#where-the-key-is-kept) |
| `~/.config/twinlex/accounts.json` | | Account tokens of the command line, written only by `twinlex-gateway`; see [cli.md](cli.md#accounts) |
| `translate --progress-json` stdout | [`progress-event.schema.json`](../packages/contracts/schema/progress-event.schema.json) (one line) | Progress events; see [cli.md](cli.md#--progress-json) |
| `assist --stdio` stdin | [`assist-request.schema.json`](../packages/contracts/schema/assist-request.schema.json) (one line) | Requests to the reading assistant (`scope` `passage` or `book`; `pdf` filled by Rust for `book`); see [cli.md](cli.md#assist) |
| `assist --stdio` stdout | [`assist-event.schema.json`](../packages/contracts/schema/assist-event.schema.json) (one line) | Events of the reading assistant: AG-UI events in an `{id, event}` envelope; see [cli.md](cli.md#assist) |
| `~/.cache/twinlex/coreml` | | macOS only: BabelDOC's layout model as compiled by Core ML (about 180 MB), written by the first translation. Deleting it only makes the next one start about 5 s later |
| `~/.cache/twinlex/rapidocr` | | RapidOCR models, downloaded on first use (31 MB); see [First downloads](reader-app.md#first-downloads) |
| `~/.cache/babeldoc` | | BabelDOC's files: `models` (layout model, 75 MB) and three Japanese fonts in `fonts` are downloaded on first use; the other `fonts`, `cmap` and `tiktoken` are copied from the app. Deleting it only makes the next translation fetch them again |
| `~/.cache/twinlex/embed/models-e5-small-v1` | | Embedding model of whole-book search (`model-int8.onnx`, `tokenizer.json`, about 135 MB), downloaded on first use from the repository's Release `models-e5-small-v1`; sizes and sha256 are fixed in `packages/engine/src/downloads.rs` and in the Python core's `embed_model.py`. Without network, download both files from that Release by hand and put them here |
| `~/.cache/pdf2zh_next/cache.v1.db` | | pdf2zh_next's machine-wide translation cache. A cache hit bypasses the review proxy, so tests and golden runs use `--ignore-cache` |
