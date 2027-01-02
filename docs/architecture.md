# Architecture

The repository is a Turborepo monorepo (npm workspaces). Each block below has one owner directory;
the code there is the authority for behaviour, this page only says where things are and why they are split this way.

| Block | Directory | Language | Role |
|---|---|---|---|
| Engine | `packages/engine` | Rust (MuPDF, ONNX Runtime) | The `twinlex` command the app runs, called the core in these pages: translation (see [below](#translation-in-the-engine)), glossary, OCR, export of notes, the reading assistant |
| Model gateway | `packages/gateway` | TypeScript (pi-ai, compiled with Bun) | `twinlex-gateway`, the one executable that calls model providers and holds the sign-ins of accounts |
| Desktop | `apps/desktop` | Rust (GPUI Kit, MuPDF) | The side-by-side reader. Runs the core as a child process; never translates by itself |
| Desktop core | `packages/desktop-core` | Rust | Everything the app does without its interface: finds and runs the core, the assistant and the accounts, the library, the files next to a translation. Depends on no UI toolkit |
| Contracts | `packages/contracts` | JSON Schema, generators | One schema per file or stream shared by the core and the app; Rust types are generated from it. They are the crate `rust/`, used by the engine and the desktop core |
| Tools | `tools/` | TypeScript (Bun), Python | Maintainer tools: building the core that the app ships, the list of updates, evaluations, documents for tests, checks of data and links |
| Sync (reserved) | `apps/sync` (not created) | | See [below](#reserved-appssync) |

## Why the blocks are split this way

- **The core is a command line, not a library or a server.** The app spawns it and reads JSONL, so the app and the
  command line run the same code, and cancelling means stopping the child's process tree (`packages/desktop-core/src/proc_tree.rs`). The app has
  no backend and no Twinlex account. Its keys stay on the user's machine in one `0600` file, and the interface
  never receives a key back (see [reader-app.md](reader-app.md#where-the-key-is-kept)).
- **Model calls are a separate executable.** The core starts `twinlex-gateway serve` at its first model call and talks to it over HTTP
  on `127.0.0.1` in OpenAI's format, so the translator, the review pass, the glossary and the assistant do not know whether a key or a
  plan pays. The gateway listens on the loopback only, at a random port, refuses any request without the token it gave the core at
  start-up, and sends no CORS header, so a web page cannot use it. It exits when its stdin closes, that is, when the core ends in any
  way. The model's prefix alone decides who is paid; nothing falls back from a plan to a key. Rate limiting, retries, cost totals
  and redaction stay in the core (`llm.rs`, `redact.rs`). Contract: [packages/gateway/README.md](../packages/gateway/README.md).
- **The layout engine is not ours.** The engine links BabelDOC and gives it a translator of its own. This is where the Vietnamese layer
  lives: glossary, review, guard, translation memory, hand edits.
- **One schema per shared format.** The schemas in `packages/contracts/schema/` own the shape, and the generated
  types are committed (CI checks them with `gen -- --check`). Each reader still keeps its own hand-written handling of
  bad data on purpose: the app refuses its own files with unknown keys, the core drops item by item. Details: [packages/contracts/README.md](../packages/contracts/README.md).

## Translation in the engine

One run is `pipeline/run.rs`; the steps and their files are in [Pipeline](#pipeline).

- **BabelDOC is a library.** The engine links the crate `babeldoc-engine` of our fork
  ([nguyenhoanrv/BabelDOC](https://github.com/nguyenhoanrv/BabelDOC), branch `twinlex`; the commit is pinned in `packages/engine/Cargo.toml`, and
  the differences from BabelDOC are listed in the fork's `rust/engine/README.md`). `pipeline/babeldoc.rs` runs its stages one by one.
- **The translator.** BabelDOC asks `translator/`, which answers from the hand edits, the partial work of an earlier run or the translation
  memory, and asks the model for the rest. The prompts and the keys of the memory are those of the versions up to 0.4, whose core was written
  in Python, so their translations are taken over without a model call.
- **The layout model** runs on ONNX Runtime (`onnx.rs`): Core ML on macOS, the processor elsewhere, always chosen by name.
- **Threads.** The steps run one after another on an ordinary thread (`pipeline/run.rs`). The model calls are async on the main thread, which
  also waits for the user who cancels; `blocking.rs` joins the two, and a call in progress ends at once.
- **Which rules found the paragraphs** is in `generator` of `paragraphs.json`. The fork measures characters better than BabelDOC does, which
  changes about one paragraph in a hundred and with it its key, so a document that a version up to 0.4 translated keeps BabelDOC's rules.
- **Pictures** (`pipeline/pictures.rs`). `ocr/` reads them: Apple Vision on a Mac, otherwise PP-OCRv6 with the models and the arithmetic of
  RapidOCR (`rapid_text.rs` and its neighbours), on the processor. `scan.rs` straightens the pages of a scan and gives them invisible text with
  MuPDF, after which they go the way of a document with text. `image_page/` paints over the text of slides and figures and writes it again;
  `picture/` has the few picture operations of OpenCV this needs, with the same results, so nothing links OpenCV.
- **After BabelDOC** (`pipeline/after.rs`) contents pages are drawn again (`contents_pages/`), then small headings, reference lists and uneven
  numbered lists are repaired (`retouch/`). Each change is tried on a copy of the page and dropped when it would hide or remove a word beside
  it. A failure in these steps leaves out the step, not the translation.
- **Rebuilds and appends** (`pipeline/book.rs`) run in a folder beside the translation, with copies of its memory and edits. Their pages are
  put into the book's PDF (`splice.rs`), and all files take their places together at the end, or none does.

## Data flow

```text
               ┌──────────── apps/desktop ─────────────┐
 PDF ─────────►│ interface (GPUI Kit, MuPDF)           │
               │   │ calls / events (typed)            │
               │ packages/desktop-core                 │
               │   ├─ translate.rs ── spawns ──────────┼──► twinlex translate --progress-json
               │   ├─ assist.rs ───── spawns ──────────┼──► twinlex assist --stdio
               │   ├─ export_notes.rs ─ spawns ────────┼──► twinlex annotate
               │   ├─ accounts.rs ─── spawns ──────────┼──► twinlex-gateway login | logout | accounts
               │   ├─ sidecar_files.rs ─ reads/writes ─┼──► app files in <out>/ (notes, chat, overrides, glossary-user.csv)
               │   └─ recents.rs ─ reads/writes ───────┼──► recents.json (app data directory)
               └───────────────────────────────────────┘
                                                            packages/engine
                                                              │ writes <out>/: PDFs, result.json, paragraphs.json,
                                                              │ translations.json, runs.jsonl, review.jsonl, ...
                                                              │ reads the app files on the next run
                                                              └─► twinlex-gateway serve (packages/gateway) ──► LLM provider
                                                                    (the user's key, or the account's tokens in accounts.json)
```

- The app passes configuration only through `--env-file`, and cleans the child's environment; see
  [reader-app.md](reader-app.md#settings). The path of the account tokens goes in `TWINLEX_ACCOUNTS_FILE`; only the gateway opens that
  file.
- The core writes every file of the output directory except the app's files; the app reads the core's files and writes
  its own only through `sidecar_files.rs`. Who writes and reads each file: [file-formats.md](file-formats.md) and the
  table in [packages/contracts/README.md](../packages/contracts/README.md).
- The contract between the app and the core (events, environment, limits) is in
  [apps/desktop/README.md](../apps/desktop/README.md#contract-with-the-core).

## Core layout

Entry: `packages/engine/src/commands/`, one file per command. `translate` goes through `pipeline::translate` (one call is one
line in `runs.jsonl` and one `done` event); `pipeline/rebuild.rs` is the rebuild path and `pipeline/append.rs` the append path, both on
top of `pipeline/book.rs`.

The reading assistant (`twinlex assist --stdio`) is part of the engine: `packages/engine/src/assist/` answers from the paragraph being
read. Whole-book search lives in `packages/engine/src/book/`: it splits every page of the original PDF into chunks (on scanned
pages, the OCR text of the translated paragraphs), embeds them once with a small multilingual model run locally by ONNX Runtime
(`embed_model.rs`: int8 multilingual-e5-small, downloaded on first use from a Release of this repository and checked by sha256), and
ranks chunks by reciprocal rank fusion of the embedding and BM25 over a query written in the book's language. Every vector is
compared; there is no vector database. `BookIndexes` builds an index lazily, once per book even when several questions wait for it,
on a thread of its own that stops at the next batch when the last waiter is cancelled. The index is stored in
`<out>/book-index/` ([file-formats.md](file-formats.md#book-index)).

### Pipeline

File names are below `packages/engine/src/`.

1. **Pages that are pictures** (`image_pages.rs`, `pipeline/pictures.rs`). A page with fewer than 50 characters in its text layer and images
   covering at least 60% of its area takes a separate path; mixed documents are split per page (`pipeline/mixed.rs`).
   - Lines are grouped into blocks to translate (paragraphs, buttons, table cells, labels) with their area, colours, Noto Sans or Serif font,
     weight and size taken from the image (`image_page/layout.rs`).
   - Blocks go through the same glossary, prompt, draft, review and guard as the other paragraphs (`image_page/translate.rs`).
   - The original text is erased and the translation drawn as real text, then checked for overflow and overlap (`image_page/render.rs`). The
     source image keeps its bytes; the erased parts are small image patches.
   - Slanted lines (a label along an arrow, a stamp) are measured, erased and drawn at their own angle (`image_page/slanted.rs`), relative
     to the page's skew, so that a crooked scan still merges into paragraphs. Near-vertical text is not covered by this.
   - Pages dense with small text (books, papers), `--ocr force` and `--image-mode babeldoc` go the way of a scan instead (`scan.rs`): each
     page is turned level, because BabelDOC ignores text that is tilted by even a few tenths of a degree, and what was read becomes
     invisible text over the picture, in reading order (`ocr/order.rs`). The result is white boxes with black text.
2. **Pass 0** (`glossary/`). Summarise the document, extract terms from blocks of 600 tokens (skipping the reference list, and only from the
   pages being translated), merge and vote on translations, the domain table wins on conflict, then LLM review passes over the table run in
   parallel. Running again with the same PDF, pages, domain table, models and version in the same directory reuses the previous table.
3. **BabelDOC** (`pipeline/babeldoc.rs`) finds the paragraphs, asks for their translations and lays out the pages that have text. The system
   prompt (`prompts/system-vi.txt`) has rules for scientific prose: keep the source's level of certainty (no dropping of hedges; "associated
   with" does not become causation), "we" becomes "chúng tôi" or "ta" depending on context, Figure/Table/Eq. become Hình/Bảng/Phương trình.
   These rules are checked by `tools/eval/style-check.py` on the sample passages of `tools/eval/blind-eval.py`.
   BabelDOC makes one paragraph of each box its layout model finds, so a box holding a numbered list, or a chapter number over its title, is
   cut first (`layout/split.rs`): a list needs three consecutive numbers with their text in one column.
4. **Translator** (`translator/`, `review/`). BabelDOC only names a glossary term in a request when the text has exactly that form, so the
   translator adds the others by our own rule (`packages/contracts/rust/src/term_match.rs`: plurals, terms cut by a line break). BabelDOC cuts
   its batches small while each one carries about 1,700 tokens of rules, so batches that wait at the same time are merged, up to three into
   one call (`merge.rs`); a batch whose paragraphs are missing from the answer is sent again alone. Paragraphs that lost a formula
   placeholder are asked again once, and so are paragraphs that lost a number when the review is off (`number_check.rs`). An answer cut at
   the model's length limit is never used. Reference entries are returned verbatim without calling the LLM. An optional review (off by
   default in the app, [`--no-review`](cli.md) on the command line) then checks meaning, numbers, terms, and missing or extra sentences. A
   guard compares its answer with the source paragraph (placeholders, numbers, length ratio); if it fails, the draft is returned.
5. **After BabelDOC** (`pipeline/after.rs`). Contents pages are drawn again ([`--no-toc`](cli.md#--no-toc)), then the text in image figures
   ([`--no-figure-labels`](cli.md#--no-figure-labels)), and the paragraph map is built
   ([file-formats.md](file-formats.md#how-the-paragraph-map-is-built)); headings BabelDOC shrank, uneven numbered lists and reference lists
   are repaired just before it is written ([`--no-retouch`](cli.md#--no-retouch)).

Japanese sources take the same path with their own prompt and domain table ([translation-runs.md](translation-runs.md#japanese-sources)).

Translations are drawn with few fonts (`pipeline/fonts.rs`): Noto Sans, Noto Serif and GoNotoKurrent, plus `SourceHanSansCN-Regular` for symbols
(→ ≤ ∈ ✓ ●) and for Chinese characters the LLM adds to the translation, also inside serif paragraphs. Three more are downloaded before the
first Japanese document is translated: `SourceHanSansJP-Regular` and `-Bold`, which draw the Japanese text left in the translation (names,
quotations, references) in Japanese glyph shapes, and `GoNotoKurrent-Bold`. An English document gets them too when it holds a character only
they have (rare kanji of names, as in 𠮷田 and 山﨑). Until then, other Japanese names in an English document are complete but drawn in Chinese
glyph shapes, which differ in a few characters.

The app does not carry the layout model, the OCR models or the Japanese fonts. `downloads.rs` fetches each set when a document first needs
it, from its original host, at a fixed revision and with its hash checked. That happens before the first call to an LLM, so a missing network
costs no money. `bundled_assets.rs` copies the fonts the app does carry into BabelDOC's cache folder.

## Desktop layout

`apps/desktop/src/` is mapped directory by directory in [apps/desktop/README.md](../apps/desktop/README.md#layout-of-src). Everything that
needs no window is in `packages/desktop-core`, which is tested without one. The app finds the core in this order: a path set by hand, the core
bundled in the app, the repository's (debug builds: the engine when it has been built), then an install on PATH (`packages/desktop-core/src/core_locator.rs`).

## Reserved: `apps/sync`

A sync backend (sign-in and library sync across devices) has been decided but is not built and is out of scope of the
monorepo restructure. Its place is `apps/sync/`, which does not exist yet. The author's stated intent is to host it on
Cloudflare; its design is otherwise open.
