# Architecture

The repository is a Turborepo monorepo (npm workspaces plus a uv workspace). Each block below has one owner directory;
the code there is the authority for behaviour, this page only says where things are and why they are split this way.

| Block | Directory | Language | Role |
|---|---|---|---|
| Core | `packages/core` | Python (uv) | The `twinlex` command: the translation pipeline on top of pdf2zh_next/BabelDOC, OCR, the review proxy, the reading assistant, annotation export |
| Model gateway | `packages/gateway` | TypeScript (pi-ai, compiled with Bun) | `twinlex-gateway`, the one executable that calls model providers and holds the sign-ins of accounts |
| Desktop | `apps/desktop` | TypeScript (React, PDF.js) + Rust (Tauri 2) | The side-by-side reader. Runs the core as a child process; never translates by itself |
| Desktop, next | `apps/desktop-gpui` | Rust (GPUI Kit, MuPDF) | The same reader without a web view; takes the place of `apps/desktop` once it is released. See [its README](../apps/desktop-gpui/README.md) |
| Desktop core | `packages/desktop-core` | Rust | Everything the app does without its interface: finds and runs the core, the assistant and the accounts, the library, the files next to a translation. Depends on no UI toolkit; the Tauri commands (`src-tauri/src/commands.rs`) only pass calls on to its `Backend` |
| Contracts | `packages/contracts` | JSON Schema, generators | One schema per file or stream shared by the core, the Rust shell and the web UI; Python, Rust and TS types are generated from it |
| Tools | `tools/` | Python | Maintainer tools: golden check, test shard runner, building and checking the bundled core, evaluation scripts, data and comment gates |
| Sync (reserved) | `apps/sync` (not created) | | See [below](#reserved-appssync) |

## Why the blocks are split this way

- **The core is a command line, not a library or a server.** The app spawns it and reads JSONL, so the app and the
  command line run the same code, and cancelling means stopping the child's process tree (`packages/desktop-core/src/proc_tree.rs`). The app has
  no backend and no Twinlex account. Its keys stay on the user's machine in one `0600` file that the web UI cannot read (it
  never receives a key back; see [reader-app.md](reader-app.md#where-the-key-is-kept)).
- **Model calls are a separate executable.** The core starts `twinlex-gateway serve` at its first model call and talks to it over HTTP
  on `127.0.0.1` in OpenAI's format, so BabelDOC, the review pass, the glossary and the assistant do not know whether a key or a
  plan pays. The gateway listens on the loopback only, at a random port, refuses any request without the token it gave the core at
  start-up, and sends no CORS header, so a web page cannot use it. It exits when its stdin closes, that is, when the core ends in any
  way. The model's prefix alone decides who is paid; nothing falls back from a plan to a key. Rate limiting, retries, cost totals
  and redaction stay in the core (`llm.py`). Contract: [packages/gateway/README.md](../packages/gateway/README.md).
- **The layout engine is not ours.** pdf2zh_next/BabelDOC only talks to an OpenAI-compatible endpoint, so the core puts
  an in-process proxy in front of the LLM (see [pipeline](#pipeline)). This is where the Vietnamese layer lives:
  glossary, review, guard, translation memory, hand edits.
- **One schema per shared format.** The intermediate files used to be declared separately in Python (the writer), Rust
  and TypeScript (twice: interfaces plus zod), a standing source of drift. The schemas in `packages/contracts/schema/` now own the shape, and the generated
  types are committed (CI checks them with `gen -- --check`). Each reader still keeps its own hand-written handling of
  bad data on purpose: Rust refuses app files with unknown keys, the web UI repairs field by field, the core drops item
  by item. Details: [packages/contracts/README.md](../packages/contracts/README.md).

## Data flow

```text
               ┌──────────── apps/desktop ─────────────┐
 PDF ─────────►│ web UI (React, PDF.js)                │
               │   │ invoke / events (typed)           │
               │ Rust shell (Tauri)                    │
               │   ├─ translate.rs ── spawns ──────────┼──► twinlex translate --progress-json
               │   ├─ assist.rs ───── spawns ──────────┼──► twinlex assist --stdio
               │   ├─ export_notes.rs ─ spawns ────────┼──► twinlex annotate
               │   ├─ accounts.rs ─── spawns ──────────┼──► twinlex-gateway login | logout | accounts
               │   ├─ sidecar_files.rs ─ reads/writes ─┼──► app files in <out>/ (notes, chat, overrides, glossary-user.csv)
               │   └─ recents.rs ─ reads/writes ───────┼──► recents.json (app data directory)
               └───────────────────────────────────────┘
                                                            packages/core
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
  its own only through typed Rust commands. Who writes and reads each file: [file-formats.md](file-formats.md) and the
  table in [packages/contracts/README.md](../packages/contracts/README.md).
- The contract between the app and the core (commands, events, channels, limits) is in
  [apps/desktop/README.md](../apps/desktop/README.md#contract-with-the-core).

## Core layout

Entry: `packages/core/src/twinlex/cli.py`. The translate command goes through `pipeline/entry.py` (one call is one
line in `runs.jsonl` and one `done` event) → `pipeline/orchestrator.py` (one run) → the steps in `pipeline/steps/`, which
share a `RunContext` (`pipeline/context.py`); `pipeline/rebuild.py` is the rebuild path and `book.py` with `splice.py`
the append path. `contracts_io.py` is the only place joining the generated types with the core's handling of bad data.

The reading assistant (`assist.py`, `twinlex assist --stdio`) answers from the paragraph being read. Whole-book search
lives in `book_index.py`: it splits every page of the original PDF into chunks (on scanned pages, the OCR text of the
translated paragraphs), embeds them once with a small multilingual model run locally by onnxruntime (`embed_model.py`:
int8 multilingual-e5-small, downloaded on first use from a Release of this repository and checked by sha256), and
ranks chunks by reciprocal rank fusion of the embedding and BM25 (`rank-bm25`) over a query written in the book's
language. Vectors are compared with numpy; there is no vector database. `BookIndexes` builds an index lazily, once per
book even when several questions wait for it, in a worker thread that stops at the next batch when the last waiter is
cancelled. The index is stored in `<out>/book-index/` ([file-formats.md](file-formats.md#book-index)).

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
3. **Review proxy** (`review.py`). pdf2zh_next only talks to an OpenAI-compatible endpoint, so an in-process proxy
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

After BabelDOC, `word_breaks.py` puts back together the words it cuts in two at a line end, `text_runs.py` joins the characters it writes
one by one into runs (the reader draws such a page several times faster), `turned_text.py` draws the original's turned text again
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
model are loaded when the translation begins. All of them rely on details of the
pinned BabelDOC version, so check them, with the golden comparison, whenever that version changes.

## Desktop layout

The web UI (`apps/desktop/src/`) and the Rust shell (`apps/desktop/src-tauri/src/`, a thin layer over `packages/desktop-core`) are mapped directory by directory in
[apps/desktop/README.md](../apps/desktop/README.md#layout). The Rust shell finds the core in this order: a path set by
hand, the core bundled in the app, the repository's `uv run`, then an install on PATH (`packages/desktop-core/src/core_locator.rs`).

## Reserved: `apps/sync`

A sync backend (sign-in and library sync across devices) has been decided but is not built and is out of scope of the
monorepo restructure. Its place is `apps/sync/`, which does not exist yet. The author's stated intent is to host it on
Cloudflare; its design is otherwise open.
