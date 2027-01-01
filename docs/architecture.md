# Architecture

The repository is a Turborepo monorepo (npm workspaces plus a uv workspace). Each block below has one owner directory;
the code there is the authority for behaviour, this page only says where things are and why they are split this way.

| Block | Directory | Language | Role |
|---|---|---|---|
| Engine | `packages/engine` | Rust (MuPDF, ONNX Runtime) | The `twinlex` command the app runs. Does `annotate`, `assist` (the reading assistant), `catalog` and `check` itself and hands every other command to the Python core; translates PDFs with a text layer when `TWINLEX_ENGINE=rust` (see [below](#translation-in-the-engine)) |
| Core | `packages/core` | Python (uv) | The same command in Python: the translation pipeline on top of pdf2zh_next/BabelDOC, OCR, the review proxy |
| Model gateway | `packages/gateway` | TypeScript (pi-ai, compiled with Bun) | `twinlex-gateway`, the one executable that calls model providers and holds the sign-ins of accounts |
| Desktop | `apps/desktop` | Rust (GPUI Kit, MuPDF) | The side-by-side reader. Runs the core as a child process; never translates by itself |
| Desktop core | `packages/desktop-core` | Rust | Everything the app does without its interface: finds and runs the core, the assistant and the accounts, the library, the files next to a translation. Depends on no UI toolkit |
| Contracts | `packages/contracts` | JSON Schema, generators | One schema per file or stream shared by the core and the app; Python and Rust types are generated from it. The Rust types are the crate `rust/`, used by the engine and the desktop core |
| Tools | `tools/` | Python | Maintainer tools: golden check, test shard runner, building and checking the bundled core, evaluation scripts, data and comment gates |
| Sync (reserved) | `apps/sync` (not created) | | See [below](#reserved-appssync) |

## Why the blocks are split this way

- **The core is a command line, not a library or a server.** The app spawns it and reads JSONL, so the app and the
  command line run the same code, and cancelling means stopping the child's process tree (`packages/desktop-core/src/proc_tree.rs`). The app has
  no backend and no Twinlex account. Its keys stay on the user's machine in one `0600` file, and the interface
  never receives a key back (see [reader-app.md](reader-app.md#where-the-key-is-kept)).
- **The engine replaces the Python core step by step.** `engine_for` in `packages/engine/src/lib.rs` is the only place that decides which of
  the two runs a command, and the first line on stderr names it. A command handed over keeps its arguments, environment, stdin, stdout and
  exit code: on macOS and Linux the Python core takes the place of the engine's process, on Windows it is a child that ends with it. Both
  use the same folders of downloaded files, under the same lock.
- **Model calls are a separate executable.** The core starts `twinlex-gateway serve` at its first model call and talks to it over HTTP
  on `127.0.0.1` in OpenAI's format, so BabelDOC, the review pass, the glossary and the assistant do not know whether a key or a
  plan pays. The gateway listens on the loopback only, at a random port, refuses any request without the token it gave the core at
  start-up, and sends no CORS header, so a web page cannot use it. It exits when its stdin closes, that is, when the core ends in any
  way. The model's prefix alone decides who is paid; nothing falls back from a plan to a key. Rate limiting, retries, cost totals
  and redaction stay in the core (`llm.py`). Contract: [packages/gateway/README.md](../packages/gateway/README.md).
- **The layout engine is not ours.** pdf2zh_next/BabelDOC only talks to an OpenAI-compatible endpoint, so the core puts
  an in-process proxy in front of the LLM (see [pipeline](#pipeline)). This is where the Vietnamese layer lives:
  glossary, review, guard, translation memory, hand edits.
- **One schema per shared format.** The intermediate files used to be declared separately in each
  language, a standing source of drift. The schemas in `packages/contracts/schema/` now own the shape, and the generated
  types are committed (CI checks them with `gen -- --check`). Each reader still keeps its own hand-written handling of
  bad data on purpose: Rust refuses app files with unknown keys, the core drops item by item. Details: [packages/contracts/README.md](../packages/contracts/README.md).

## Translation in the engine

The engine translates English PDFs that have a text layer, rebuilds them and adds pages to them. What needs text read from an image still
goes to the Python core: scans, pages that are only a picture, pages with a picture that may have labels (unless `--no-figure-labels` is
given), and a translation that already has text drawn on pictures. So do Japanese, `--ocr force`, `--image-mode overlay` and extra arguments
for pdf2zh_next. `is_ours` in `packages/engine/src/commands/translate.rs` and `packages/engine/src/pipeline/scope.rs` say so for
`engine_for`. A translation made by one core can be rebuilt and extended by the other. For development, `TWINLEX_ENGINE` is `python` to leave
all translations to the Python core, or `rust` to give the engine all of them: it
reads and draws pictures too, but the documents above are not its own by default yet.

- **BabelDOC is a library.** The engine links the crate `babeldoc-engine` of our fork
  ([nguyenhoanrv/BabelDOC](https://github.com/nguyenhoanrv/BabelDOC), branch `twinlex`; the commit is pinned in `packages/engine/Cargo.toml`, and
  the differences from BabelDOC are listed in the fork's `rust/engine/README.md`). `pipeline/babeldoc.rs` runs its stages one by one.
- **No proxy.** BabelDOC asks `translator/`, which answers from the hand edits, the translation memory or the partial work, and asks the
  model for the rest: merged requests, review, guard, as functions. The prompts and the keys of the memory are those of the Python core, so a
  document translated by one is taken over by the other without a model call.
- **The layout model** runs on ONNX Runtime (`onnx.rs`): Core ML on macOS, the processor elsewhere, always chosen by name.
- **Threads.** The steps run one after another on an ordinary thread (`pipeline/run.rs`). The model calls are async on the main thread, which
  also waits for the user who cancels; `blocking.rs` joins the two, and a call in progress ends at once.
- **Which rules found the paragraphs** is in `generator` of `paragraphs.json`. The fork measures characters better than BabelDOC does, which
  changes about one paragraph in a hundred and with it its key, so a document that the Python core translated before keeps BabelDOC's rules.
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
                                                            packages/engine, packages/core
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

Entry: `packages/core/src/twinlex/cli.py`. The translate command goes through `pipeline/entry.py` (one call is one
line in `runs.jsonl` and one `done` event) → `pipeline/orchestrator.py` (one run) → the steps in `pipeline/steps/`, which
share a `RunContext` (`pipeline/context.py`); `pipeline/rebuild.py` is the rebuild path and `book.py` with `splice.py`
the append path. `contracts_io.py` is the only place joining the generated types with the core's handling of bad data.

The reading assistant (`twinlex assist --stdio`) is part of the engine: `packages/engine/src/assist/` answers from the paragraph being
read. Whole-book search lives in `packages/engine/src/book/`: it splits every page of the original PDF into chunks (on scanned
pages, the OCR text of the translated paragraphs), embeds them once with a small multilingual model run locally by ONNX Runtime
(`embed_model.rs`: int8 multilingual-e5-small, downloaded on first use from a Release of this repository and checked by sha256), and
ranks chunks by reciprocal rank fusion of the embedding and BM25 over a query written in the book's language. Every vector is
compared; there is no vector database. `BookIndexes` builds an index lazily, once per book even when several questions wait for it,
on a thread of its own that stops at the next batch when the last waiter is cancelled. The index is stored in
`<out>/book-index/` ([file-formats.md](file-formats.md#book-index)).

The Python core still has the same assistant (`assist.py`, `book_index.py`, `embed_model.py`), which only `uv run twinlex assist` runs.
Both read and write the same index folder and send the same prompts, the files in `packages/engine/src/assist/prompts/`, which the
engine is compiled with: change one of the two assistants only together with the other.

### Pipeline

1. **Image-only pages** (`imagepage/`). A page with fewer than 50 characters in its text layer and images covering at
   least 60% of its area takes a separate path; mixed documents are split per page.
   - Apple Vision or RapidOCR reads the text. `vision.py` chooses the engine; `rapid.py` is the RapidOCR version
     (detection boxes enlarged 1.8, line boxes shrunk vertically to the ink, word boxes enlarged by 0.16 of the line
     height). RapidOCR loses to Vision on slides with photo backgrounds; this configuration passed a per-image-group
     comparison with Vision (2026-11-25).
   - Lines are grouped into translation blocks (paragraphs, buttons, table cells, labels) with their container, colour,
     Noto Sans or Serif font, weight and size taken from the image (`layout.py`).
   - Blocks go through the same glossary, prompt, draft, review and guard as the BabelDOC path (`translate.py`).
   - The original text is erased and the translation redrawn as real text, then checked for overflow and overlap
     (`render.py`). The source image keeps its bytes; the erased parts are small image patches.
   - Diagonal lines (a label along an arrow, a stamp) are measured, erased and redrawn at their own angle
     (`rotated.py`, also used for text in image figures). The OCR engine's four corners give the angle, relative to the
     page's skew so that a crooked scan still merges into paragraphs. Near-vertical text is not covered by this.
   - Scanned pages dense with small text (books, papers) and `--image-mode babeldoc` go instead through OCRmyPDF
     (`ocr.py`) with the RapidOCR plugin (`ocr_rapid.py`: PP-OCRv6 small, CJK lines dropped, reading order by XY-cut so a
     two-column page reads the whole left column before the right) when 80% of the pages have no text layer. Pages are
     straightened (`--deskew`, because a scan tilted by even a few tenths of a degree gives a slanted text layer that
     BabelDOC ignores, and the whole page goes untranslated), then the text layer is moved above the image, because
     OCRmyPDF draws it below the image and the translation would be hidden by the image. The result is white boxes with
     black text.
2. **Pass 0** (`glossary.py`). Summarise the document, extract terms from blocks of 600 tokens (skipping the reference
   list, and only from the pages being translated), merge and vote on translations, the domain table wins on conflict,
   then LLM review passes over the table run in parallel. Running again with the same PDF, pages, domain table, models and
   version in the same directory reuses the previous table. It writes a CSV for pdf2zh_next's `--glossaries`;
   BabelDOC's own term extraction is turned off.
3. **Review proxy** (`review.py`). BabelDOC only puts a glossary term in a request when the text has exactly that form, so the proxy
   adds the others by the core's own rule (`term_match.py`: plurals, terms cut by a line break). pdf2zh_next only talks to an OpenAI-compatible endpoint, so an in-process proxy
   receives BabelDOC's requests and gets the draft through the model gateway (any provider). BabelDOC cuts its batches small while
   each one carries about 1,700 tokens of rules, so batches that wait at the same time are merged, up to three into one
   call (`merge.py`); a batch whose paragraphs are missing from the answer is sent again alone. Paragraphs that lost a
   formula placeholder are asked again once, and so are paragraphs that lost a number when the editor pass is off
   (`number_check.py`). An answer cut at the model's length limit is never used. Reference entries are returned verbatim
   without calling the LLM. An
   optional editor pass (off by default in the app, [`--no-review`](cli.md) on the command line) then checks meaning,
   numbers, terms, and missing or extra sentences. A guard compares the review with the source paragraph (placeholders,
   numbers, length ratio); if it fails, the draft is returned.
4. **pdf2zh_next** translates and rebuilds the pages that have a text layer with the Vietnamese system prompt
   (`prompts/system-vi.txt`). The prompt has rules for scientific prose: keep the source's level of certainty (no
   dropping of hedges; "associated with" does not become causation), "we" becomes "chúng tôi" or "ta" depending on
   context, Figure/Table/Eq. become Hình/Bảng/Phương trình. These rules are checked by `tools/eval/style-check.py` on the
   sample passages of `tools/eval/blind-eval.py`.
   BabelDOC makes one paragraph of each box its layout model finds, so a box holding a numbered list, or a chapter number over
   its title, is cut first (`layout_split.py`): a list needs three consecutive numbers with their text in one column.
   BabelDOC moves the glyphs of a formula with its sentence but not the strokes TeX draws as fraction bars and root
   overlines, so the copy it reads has them as thin filled rectangles (`math_rules.py`). A rule BabelDOC cannot tie to a
   formula then stays where it was; a formula it only partly recognises can still come out broken.

After BabelDOC, `word_breaks.py` puts back together the words it cuts in two at a line end, `text_runs.py` puts the text of scanned
pages back into reading order and joins the pieces a line is written in (the reader draws such a page several times faster), `turned_text.py` draws the original's turned text again
(BabelDOC keeps only level text and text read upwards, so a title down the margin or a slanted watermark was lost),
contents pages are redrawn by `tocpage/` ([`--no-toc`](cli.md#--no-toc)), text in image figures by
`imagepage/figures.py` ([`--no-figure-labels`](cli.md#--no-figure-labels)), and the paragraph map is built
([file-formats.md](file-formats.md#how-the-paragraph-map-is-built)); just before it is written, `paragraph_retouch.py`
redraws headings BabelDOC shrank, evens out numbered lists whose items it shrank (`list_retouch.py`, which also puts dot leaders
and page numbers back) and restores reference lists from the original page ([`--no-retouch`](cli.md#--no-retouch)). Japanese sources take the same path with their own
prompt and domain table ([translation-runs.md](translation-runs.md#japanese-sources)).

The bundled BabelDOC fonts are trimmed: only the English font families (Noto Sans, Noto Serif, GoNotoKurrent), plus
`SourceHanSansCN-Regular` as the fallback for symbols (→ ≤ ∈ ✓ ●) and for Chinese characters the LLM adds to the
translation, instead of the 34 Chinese, Japanese and Korean fonts before. Three more are downloaded before the first Japanese
document is translated: `SourceHanSansJP-Regular` and `-Bold`, which draw the Japanese text left in the translation (names,
quotations, references) in Japanese glyph shapes, and `GoNotoKurrent-Bold`. An English document gets them too when it holds a
character only they have (rare kanji of names, as in 𠮷田 and 山﨑). Until then, other Japanese names in an English document are
complete but drawn in Chinese glyph shapes, which differ in a few characters.
Those symbols and Chinese characters are always drawn with Source Han Sans, even inside serif paragraphs. This also
applies when running from the repository; details in `packages/core/src/twinlex/babeldoc_fonts.py`.

The app does not carry the layout model, the OCR models or the Japanese fonts. `downloads.py` fetches each set when a document
first needs it, from its original host, at a fixed revision and with its hash checked; `pipeline/steps/assets.py` does that before the
first call to an LLM, so a missing network costs no money. `bundled_assets.py` copies the fonts the app does carry into BabelDOC's cache.

BabelDOC itself is not forked. Three modules change it right after it is imported, also in the child process where
pdf2zh_next runs it (`after_import.py`, `babeldoc_child.py`): `babeldoc_fonts.py` (above), `babeldoc_layout.py` (faster
and lighter layout model, same answers) and `babeldoc_tap.py` (data of the paragraph map, read while the run waits for the
LLM). `babeldoc_child.py` starts that child process while the glossary is being extracted, so that BabelDOC and its layout
model are loaded when the translation begins. The version is pinned by an override in the root `pyproject.toml`, because
pdf2zh_next still asks for an older one. All of these modules rely on details of that version, so check them, with the golden comparison, whenever that version changes.

## Desktop layout

`apps/desktop/src/` is mapped directory by directory in [apps/desktop/README.md](../apps/desktop/README.md#layout-of-src). Everything that
needs no window is in `packages/desktop-core`, which is tested without one. The app finds the core in this order: a path set by hand, the core
bundled in the app, the repository's (debug builds: the engine when it has been built, else `uv run`), then an install on PATH (`packages/desktop-core/src/core_locator.rs`).

## Reserved: `apps/sync`

A sync backend (sign-in and library sync across devices) has been decided but is not built and is out of scope of the
monorepo restructure. Its place is `apps/sync/`, which does not exist yet. The author's stated intent is to host it on
Cloudflare; its design is otherwise open.
