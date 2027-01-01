# Command line

The `twinlex` command is the translation core. The one in the app is the Rust engine (`packages/engine`), which does `annotate`,
`assist`, `catalog`, `check` and the translations it can do itself, and hands the rest to the Python core (`packages/core`) beside it; `uv run twinlex` is
the Python core alone. The options, output and exit codes are the same, and the first line on stderr says which of the two ran. Its `--help` text, messages and errors are in
Vietnamese; this page describes them in English. The authority for the exact flags is
`uv run twinlex <command> --help`, built in `packages/core/src/twinlex/cli.py`.

| Command | Purpose |
|---|---|
| `translate <file.pdf>` | Translate a PDF into a Vietnamese PDF |
| `glossary <file.pdf> --out <glossary.csv>` | Run only pass 0: extract and review the glossary (accepts `--pages`, `--core`, `--no-review`, `--source-lang`) |
| `ocr <scan.pdf> <out.pdf> [--lang eng\|jpn]` | OCR a scanned PDF into a PDF whose text layer sits above the image |
| `proxy [--port 8765] [--log FILE] [--dump FILE] [--no-review]` | Run the review proxy on its own, for the evaluation scripts or debugging (`--dump` writes every request; `--log` the paragraphs changed or rejected) |
| `annotate <file.pdf> --notes <out>/notes.json --side src\|dst --out <file>` | Export the reader's highlights and notes as PDF annotations |
| `assist --stdio` | The resident reading assistant of the reader app |
| `check --env-file FILE [--model M]` | Check the configuration and the connection to the model |
| `catalog [--provider ID [--live --env-file FILE [--base-url URL]]]` | List the providers, or one provider's models (the reader app's model picker) |

`twinlex --version` prints the version.

## Configuration

Copy `.env.example` to `.env` in the directory you run the command from, fill in your provider's key and choose a
model. The variables are read by `packages/core/src/twinlex/config.py`; every one can be overridden on the
command line (`--model`, `--review-model`, `--glossary-model`, `--api-base`, `--qps`, `--workers`, `--env-file`).

| Variable | Meaning |
|---|---|
| `*_API_KEY` and others | The provider's key (`OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `OPENAI_API_KEY`, `DEEPSEEK_API_KEY`, ...). Some providers have other names (`HF_TOKEN`) or need several variables (Amazon Bedrock, Azure OpenAI, Google Vertex AI, Cloudflare): `twinlex catalog` lists them as `fields` and `required_sets` |
| `TWINLEX_MODEL` | Translation model, `<prefix>/<model>` (default `openrouter/deepseek/deepseek-chat`; for example `anthropic/claude-sonnet-4-5`, `gemini/gemini-2.5-pro`). The prefix alone decides who is paid: a provider's prefix uses its key, an [account's prefix](#accounts) uses the sign-in |
| `TWINLEX_REVIEW_MODEL`, `TWINLEX_GLOSSARY_MODEL` | The review pass and pass 0 can use a model other than the translation model. Pass 0 costs as many tokens as the translation pass, so a cheap model suits it |
| `TWINLEX_API_BASE` | Your own OpenAI-compatible server (Ollama, LM Studio), used with `openai/<model name>` or `other/<model name>` |
| `TWINLEX_CUSTOM_API_KEY` | The key of that own server. Once `TWINLEX_API_BASE` (or `--api-base`) is set **and this variable is present, even empty**, the core sends exactly this value (a placeholder when empty) and never `OPENAI_API_KEY` or another provider's key, so a real key cannot reach an arbitrary URL. A `.env` without this variable behaves as before: the server receives the key of the provider the model name starts with (`OPENAI_API_KEY` for `openai/...`). The reader app always writes it for its "Other" provider |
| `TWINLEX_QPS` | Default 8. Both limits the requests per second and decides how many translation calls run in parallel. On 429 errors from the provider, lower it to 4 |
| `TWINLEX_MERGE_BATCHES` | Default 3: how many of BabelDOC's small batches may share one LLM call. Set 1 to send each batch on its own, for a model that skips paragraphs in longer requests |
| `TWINLEX_WORKERS` | Default 16. Number of threads of pass 0 and number of contents pages translated at once |
| `TWINLEX_PROVIDER_SORT` | With OpenRouter models, every call asks for the fastest provider of that model: `throughput` (default), `latency`, `price`, or `default` to let OpenRouter split as before. 429 errors are retried up to 6 times over about a minute |
| `TWINLEX_GATEWAY` | Path of the `twinlex-gateway` executable. Without it the core takes the one bundled with it, then the repository's build |
| `TWINLEX_ACCOUNTS_FILE` | File with the tokens of signed-in [accounts](#accounts) (default `~/.config/twinlex/accounts.json`, or below `$XDG_CONFIG_HOME`; on Windows `%LOCALAPPDATA%\twinlex\accounts.json`) |
| `TWINLEX_ENGINE` | For development: `python` leaves every translation to the Python core; `rust` gives every document to the Rust engine ([which ones it takes without it](architecture.md#translation-in-the-engine)) |
| `TWINLEX_IMAGE_OCR` | `vision` or `rapid`: force the engine that reads image-only pages |
| `TWINLEX_DEBUG_IMAGEPAGE` | `1` writes layout debug images into `imagepage-debug/` (Python core) |

Keys are read only from the environment and from `--env-file` (default `.env` in the current directory); no other `.env` is
loaded. The value of every variable that holds a secret is redacted from `run.log`, stderr and the JSONL events.

DeepSeek has switched off `deepseek/deepseek-chat`: the core calls `deepseek/deepseek-flash` instead, with the same key, and says so on
stderr. `openrouter/deepseek/deepseek-chat` is another service and is not affected.

### Accounts

A model can also be paid by an account you signed in to: `claude/`, `chatgpt/`, `kimi-code/`, `meta-muse/`, `supergrok/` and
`openrouter-account/`. What they are, and what has not been tried with a real account, is in
[Use your own plan](reader-app.md#use-your-own-plan).

`twinlex` has no sign-in command of its own. The gateway has one, and the core uses the tokens it saved:

```bash
packages/gateway/dist/twinlex-gateway login claude      # prints the address of the page to open; closing stdin cancels
packages/gateway/dist/twinlex-gateway accounts          # which accounts are signed in
packages/gateway/dist/twinlex-gateway logout claude     # deletes the tokens from this machine
twinlex translate paper.pdf --model claude/claude-haiku-4-5
```

The reader app keeps its tokens in a file of its own, so signing in there does not sign in the command line, or the other way round.
A model of an account that is not signed in is refused before the run starts; the core never falls back to an API key. An account
cannot be combined with `TWINLEX_API_BASE`.

### When the provider refuses to go on

A refused key or sign-in, a used-up quota or an empty balance ends the run at once with status `error`, instead of leaving the rest of the
document in English. The finished paragraphs are kept, and the next run translates only the rest, also with another model; see
[resuming](translation-runs.md#resuming-after-a-failure-or-a-cancel). A 429 that only means "too many calls at once" is retried.

## `translate` options

The ones used most often. Positional: the PDF, then optional arguments for pdf2zh_next after `--`.

| Option | Meaning |
|---|---|
| `--out DIR` | Output directory (default `<name>-vi/` next to the source file) |
| `--no-review` | Do not review the translated paragraphs: faster and about half the cost. The glossary is still reviewed, because it takes only a call or two and a wrong term would be wrong everywhere |
| `--glossary file.csv` | Use an existing glossary (`source,target,tgt_lng`), skipping pass 0 |
| `--core file.csv` | Domain table used as a reference by pass 0 (default: the bundled AI/NLP table `packages/core/src/twinlex/data/ai-vi.csv`) |
| `--pages 1-3,7` | Translate only some pages (syntax `1,3,5-8`, `5-` to the end, `-3` from page 1); pass 0 also extracts terms only from those pages. Page numbers outside the document are dropped; an empty `--pages` means the whole document, except with `--append`, where it is refused. A normal translation into a directory that already holds a translation made of several parts must cover every translated page; otherwise it fails and suggests `--append` (so the other parts do not turn back into English) |
| `--append` | Translate the pages of `--pages` that are not translated yet into the book translation already in `--out` (both required). Only new pages call the LLM; the translation, paragraph map, translation memory, highlights, notes and edits of the old part stay as they are, including glossary edits waiting for a rebuild. See [long books](translation-runs.md#long-books-translated-in-parts). Not combined with `--rebuild` or `--ignore-cache` |
| `--retranslate reuse\|fresh` | Only with `--append`: the already translated pages of `--pages` are translated again too, instead of being skipped. `reuse` lays them out again from the translation memory (almost no LLM calls: the way to pick up a layout fix such as contents pages); `fresh` sends their paragraphs to the LLM again. Hand edits apply in both modes. See [translating pages again](translation-runs.md#translating-pages-again) |
| `--image-mode auto\|overlay\|babeldoc` | How image-only pages are handled. `auto` (default): Apple Vision (macOS) or RapidOCR (elsewhere) reads the text, then the translation is redrawn on the image with colour, font and size taken from the image. `overlay`: always redraw, fail if the machine has no engine. `babeldoc`: RapidOCR OCR then BabelDOC (white boxes, black text, colour and font lost) |
| `--ocr force` / `--ocr skip` | Force the RapidOCR + BabelDOC OCR path for the whole document (`force`), or skip that path's scan detection (`skip`). Default `auto`: pages that are pictures with fewer than 50 characters are read. The Rust engine never writes text over characters a page already has, reports pages that stay unread (`unread_pages`), and with `force` keeps pages with text as text |
| `--source-lang auto\|en\|ja` | Language of the document. Default `auto`: detected from the PDF's text; for a scan, a quick OCR of the first pages; if a scan gives too little evidence, it fails and asks you to choose. The OCR language follows the source language. Rebuild and append use the language of the existing translation; passing a different flag fails. `--ocr-lang eng\|jpn` is an old alias (`en`, `ja`), hidden from `--help`. See [Japanese sources](translation-runs.md#japanese-sources) |
| `--ignore-cache` | Translate again even if BabelDOC has a cache, and extract the glossary again instead of reusing the previous run's |
| `--rebuild` | Rebuild the translation already in `--out`; see [below](#--rebuild) |
| `--no-toc` | Do not rebuild contents pages; see [below](#--no-toc) |
| `--no-figure-labels` | Do not translate text inside image figures; see [below](#--no-figure-labels) |
| `--no-retouch` | Keep BabelDOC's shrunk headings and reflowed reference lists; see [below](#--no-retouch) |
| `--port PORT` | Port of the review proxy (default 8765) |
| `--timeout SECONDS` | Timeout of each translation request |
| `--progress-json` | Machine-readable progress on stdout; see [below](#--progress-json) |
| `--cancel-on-stdin-eof` | Cancel (clean up, then exit with code 130) when stdin is closed; the app uses it on Windows, which has no SIGTERM |
| `--env-file`, `--model`, `--review-model`, `--glossary-model`, `--api-base`, `--qps`, `--workers` | Override the [configuration](#configuration) |
| `-- <arguments>` | Passed straight to pdf2zh_next, for example `-- --no-watermark` |

### `--rebuild`

Rebuilds the translation already in `--out` from `translations.json` plus the hand edits (`overrides.json`,
`glossary-user.csv`); only paragraphs that are missing, or that contain a term just edited, call the LLM.

- A paragraph contains a term when the term is one of its words, with or without an ending ("plan" in "planning"). A long
  term also counts inside another word ("design" in "redesign"); a short one or an abbreviation does not ("AF" in
  "after"). The rule is in `term_match.py`.
- Only pages with a paragraph that differs from what it should be are run again: a hand edit not applied yet, a
  paragraph just restored to the machine translation, a paragraph containing a term just edited, and every paragraph
  with the same source text as those (such as running headers). A restored paragraph that the machine never translated,
  because it had its edit from the start, calls the LLM. The two neighbouring translated pages of each such page
  are run too, because BabelDOC splits paragraphs using the neighbouring pages as well, so running one page alone can
  make an edit stop matching. Other pages keep their file unchanged.
- When no page is affected, BabelDOC does not run and the LLM is not called. Without a usable paragraph map, every
  translated page is rebuilt as before.
- It reuses the glossary and the translated pages of the previous run.
- It runs in a temporary directory, then swaps: if it fails or is cancelled, the old translation stays intact (the
  failed run is written to `last-run.json`).
- `result.json` gets `rebuild: true`, `rebuilt_pages` (the pages run again, empty when there was nothing to do),
  `first_run` (information about the first translation), and `proxy_stats` gets `override`, `memory`, `llm_items`.
- Neighbouring pages come from the translation memory, so they cost no LLM call, but their lines may break slightly
  differently.

### `--no-toc`

By default, contents pages (and lists of figures and tables) are redrawn with the Vietnamese entry titles in the
columns of the original page instead of BabelDOC's version, because BabelDOC merges contents lines into prose.

- For scanned PDFs, the page is built from the OCRed version (the straightened image). Text positions come from the OCR
  layer (corrected for the page's remaining skew); the original text in the image is erased with clean paper from the
  same row, then the Vietnamese text is drawn on top. Font size, italics and ink colour are measured from the image, and
  page numbers are pasted back from the original ink strokes. Bold is not detected yet.
- Leaders (dot characters, round dots or dashes) are erased and redrawn between the entry title and the page number.
  An entry too long for the free space stays in English.

`--no-toc` keeps BabelDOC's result for those pages.

### `--no-figure-labels`

By default, on pages that have a text layer, large enough images (short side from 80 pt) without vector text are read
by OCR (Apple Vision or RapidOCR, as for image pages). The labels (diagrams, axis labels, legends, tables captured as
images) are translated through the same glossary, review pass and guard, then redrawn on the figure in the
Vietnamese PDF. Vertical labels, numbers, symbols and blocks of fewer than 3 letters stay as they are. Vector text in
figures is translated by BabelDOC.

The result is recorded under `figures` in `result.json`, and the labels appear in `paragraphs.json` with `kind`
`image`. An error in this step is only a warning; BabelDOC's version is kept. `--no-figure-labels` turns the step off.

### `--no-retouch`

By default, three things BabelDOC lays out badly are repaired on the Vietnamese PDF while the paragraph map is
built, so the map's boxes match what is drawn:

- A one-line heading drawn below 90% of its original size (BabelDOC keeps the heading box as wide as the English text
  and shrinks the longer Vietnamese one) is redrawn at the original size, weight, serif style and colour, extending to
  the right up to the column edge or the first thing in the way. If it still does not fit, it shrinks to 80% of the
  original size, then wraps when there is room below; otherwise BabelDOC's version stays. A heading with italic,
  superscript or formula parts is left alone, since the redraw uses one plain font.
- A numbered list with an item drawn below 95% of its original size is redrawn whole at one size, with each number and
  text where the original has them, widened to the right (shrunk at most to 80%). Contents lines get their dot leader and
  page number back. A list with monospace, italic, superscript or formula parts is left alone.
- A reference list is replaced with the same region of the original page: original language, one entry per line,
  underlines in place and links clickable. BabelDOC would merge the entries into one paragraph, leave the URL
  underlines at their old positions and drop the links. A paragraph counts as a reference when it follows a bold or
  larger heading such as "References", "Bibliography", "参考文献" or "Tài liệu tham khảo" (up to the next heading) and
  looks like an entry (a year, a URL, a DOI or a leading number); outside such a section, only a list `[1] … [2] …`
  numbered in order with a URL in every entry counts. A reference you edited by hand keeps your translation. The
  paragraph map keeps the machine translation in `dst_raw`, so a rebuild is not reported as pending.

Each change is tried on a copy of the page first and dropped when it would erase or draw over another word of the
page (the log counts these). Pages keep their page objects, so the PDF outline and links pointing at them stay valid.
All outputs are replaced together only when every one is ready. Scanned PDFs and rotated pages are left alone. An error
in this step is only a warning; BabelDOC's version is kept.
`--no-retouch` turns the step off.

## `--progress-json`

stdout carries only JSON, one event per line (`stage`, `progress`, `done`, `error`); the human-readable log goes to
stderr. Meant for other programs that call `twinlex`; cancel with SIGTERM (exit code 130).

- `stage` and `progress` carry `cost_usd`: the money the run has spent so far. It never decreases, the last event before
  `done` equals `result.cost_usd`, and it is `null` when a call's price is unknown or a plan pays for it.
- The `prepare` stage only occurs when a run has to download something first (the layout model, OCR models, Japanese fonts),
  once per set of files, and always before a call that costs money. `percent` starts again at 0 in the stage after it.
- `error` may carry `code`, why the run failed (the same as `error_code` in `result.json`):
  - model calls: `auth`, `plan_limit`, `billing`, `gateway`, `network`, `rate_limit`, `truncated`...;
  - files: `disk_full`, `file_access` (no permission, or another program holds the file);
  - `asset_download`: the `prepare` stage could not download a file; nothing was paid for, and `message` says where to get
    the files by hand and where to put them;
  - an input PDF refused before anything is read or paid for: `pdf_password`, `pdf_broken`, `pdf_translated` (already a
    translation). Such a run creates no output folder and no `result.json`.
- A model answer cut at its length limit is never used. The paragraph stays in the source language when asking for it alone
  is cut too, and the run still ends `ok` (`proxy_stats.truncated` counts the answers).
- With `--no-review`, a paragraph whose translation has lost a number of the source, or changed its value, is asked once
  more; the new version is taken only if every number is there (`proxy_stats.number_retries`, `number_fixed`).
- `done` carries the content of `result.json`.
- The shape is `packages/contracts/schema/progress-event.schema.json`; the emitter is
  `packages/core/src/twinlex/events.py`. New fields are only added; old fields never change meaning.

The reader app refuses a core too old to have `--progress-json`.

## `check`

`twinlex check --env-file <file> [--model <m>]` checks the configuration and the connection:

- reads the configuration file (as the translate command does);
- sends the cheapest request (one output token, no retry) to the model through the [model gateway](../packages/gateway/README.md);
- prints exactly one JSON line `{"ok", "model", "latency_s", "price_known", "error"}`. `price_known` means the provider
  or the gateway's catalog knows the model's price (`false` for a model paid by a plan); `error` has the key redacted; the key is never printed.

Exit code 0 when `ok`, 1 otherwise. A missing file, a missing key, a wrong model or a network error all give
`ok: false` with the reason. Without `--model`, it checks `TWINLEX_MODEL` of the file, then the default model.

## `catalog`

`twinlex catalog` prints exactly one JSON line (schema `packages/contracts/schema/model-catalog.schema.json`).

- Without options: the provider table: `id`, label, model `prefix`, `auth` (`api_key`, `account` or `none`), `billing` (`api` or
  `plan`), the variables (`fields`) and which of them are enough (`required_sets`), whether a base URL is needed, default model, and
  whether `--live` works. The table is in `packages/gateway/src/providers.ts`; the core and the reader app have no list of their own.
- `--provider ID`: that provider's chat models with their price per million tokens, from the list bundled with the gateway, so it
  works offline and is fixed by the gateway's version. It is a suggestion list, not what the provider serves now, and `other`
  has no entries in it. Models paid by a plan have no price.
- `--provider ID --live --env-file FILE`: asks the provider itself (10 s timeout) with that provider's key from the
  file, or with the account's sign-in; `other` needs `--base-url` and uses only `TWINLEX_CUSTOM_API_KEY`. Models that are not for text
  (embedding, speech, image) are kept and marked `chat: false`. A provider with `live: false` has no such list.

Errors go to stderr with exit code 1; keys are redacted.

## `assist`

`twinlex assist --stdio` is the reading assistant that stays running for the reader app.

- Requests arrive as JSONL on stdin: `{"id", "type": "ask", "mode": "explain|chat", "model", "out_dir", "selection",
  "paragraph_id", "side", "messages", "scope", "pdf"}` or `{"id", "type": "cancel"}`. Shape:
  `packages/contracts/schema/assist-request.schema.json`. `scope` is `passage` (default) or `book`; a `book` question
  must be `chat` and carry `pdf`, the absolute path of the book's original PDF. The app's interface never sends `pdf`:
  Rust fills it from a PDF it has opened (or the library) whose derived output folder is `out_dir`, and refuses the
  question otherwise.
- Events stream as JSONL on stdout. `{"type": "ready", "version"}` comes once, and `{"type": "error", "message"}`
  reports a line that belongs to no question (not JSON, too large, no `id`). Everything about a question is an
  [AG-UI](https://docs.ag-ui.com) event (camelCase keys) in the envelope
  `{"id": "<request id>", "event": {...}}`: the envelope is needed because several questions share one stdout and
  AG-UI text events carry no run id. Shape of the envelope: `packages/contracts/schema/assist-event.schema.json`.
- A question is one AG-UI run: `RUN_STARTED` (`threadId` is a hash of `out_dir`, `runId` is the request id),
  `TEXT_MESSAGE_START`, `TEXT_MESSAGE_CONTENT` (`delta`)…, `TEXT_MESSAGE_END`, then `RUN_FINISHED` with
  `result.usage` (`prompt_tokens`, `completion_tokens`, `cost_usd`, null when the price is unknown) or `RUN_ERROR`
  with `message` and `code`. Only `RUN_FINISHED` and `RUN_ERROR` end a question.
- `RUN_ERROR` codes: `cancelled` (stopped after `cancel`; the app keeps what has arrived), `bad_request`, `busy`
  (id in use, more than 8 questions at once), `timeout` (300 s), `llm` (provider error, missing key), `book_index`
  (the book index could not be built or the search model could not be loaded), `internal`.
  The app itself writes `interrupted` when the process stops or restarts under a question (nothing is kept), and
  turns a `cancelled` the user did not ask for into `interrupted`.
- The context sent to the LLM holds the source paragraph and its translation (from `paragraphs.json`), the glossary
  terms found in the paragraph, and the document's summary and domain. Text taken from the document, also what the reader
  quotes in this question and in earlier ones, is wrapped in delimiters with a random code, and the prompt states that it is data, not instructions.
  Such a message starts with `Trích đoạn: "`; the quote ends at the first `"` followed by a blank line, so the app removes
  blank lines inside it. A message without that end is a quote as a whole.
- A `book` question adds, before the answer text, one tool call `search_book` (`toolCallId` `<id>.search`, parent
  `<id>.answer`) that the core runs itself:
  - the book index (small embedding model on the machine plus BM25, built once per output folder and extended when
    pages get translated) is checked inside step `index`; while it is built, `ACTIVITY_SNAPSHOT` (`messageId`
    `<id>.index`, `activityType` `book_index`, `content` `{stage: start|download|index|done, done, total}`) is sent at
    most once a second and at least every 10 s. The build is outside the 300 s timeout, and `cancel` stops it;
  - step `rewrite` is one short call to the request's model that turns the question (and the previous one, for a
    follow-up) into a search query and keywords in the book's language (from `result.json`, English by default). No
    book text is sent in it; on any failure the question itself is the query;
  - `TOOL_CALL_ARGS` carries `{query, keywords}`, then `TOOL_CALL_END`, then `TOOL_CALL_RESULT` (`role` `tool`) with
    `{passages: [{n, page, translated, box, paragraph_id?, excerpt}], skipped_pages, below_threshold}`: at most 8
    excerpts, 2 per page, numbered as the answer cites them (`[n]`). `box` is the excerpt on the original page in the
    `paragraphs.json` `src_box` frame;
  - the answer is written only from those excerpts, each fenced like the paragraph of a `passage` question. When the
    best match is below the threshold, the four closest excerpts are still sent with an instruction to say the book
    does not contain the answer if they do not. An empty index answers "Không tìm thấy…" without calling the LLM.
  `result.usage` is the sum of the rewrite and answer calls; `cost_usd` is null when the rewrite call failed or took
  too long, because its price is then unknown. Every turn searches again; earlier answers are sent
  back as text only, with their `[n]` rewritten to `[tr.N]` (page N) by the app.
- An empty `model` in the request uses `TWINLEX_MODEL` of the env file, then the core's default model (the same
  order as the translation pass).
- A missing key makes each request return a Vietnamese `RUN_ERROR`; the process does not die. It exits when stdin closes.

Options: `--env-file` (default `.env` in the current directory), `--api-base`.

## `annotate`

`twinlex annotate <pdf> --notes <out>/notes.json --side src|dst --out <file>` exports the reader's highlights and
notes as PDF annotations to open in Preview.

- `--side src` is the original, `dst` the translation. A highlight made on the other side, or a "needs review" one, is
  mapped to the whole paragraph. `--map` points at `paragraphs.json` (default: next to `notes.json`).
- Only `notes.json` version 2 is accepted. The annotation colour follows `color`: yellow (255, 205, 0) is a key point,
  blue (56, 132, 255) needs review, red (240, 68, 56) is a wrong translation, green (52, 168, 83) is a memo. A highlight
  with no colour or an unknown colour is skipped with a reason.
- The core writes the file and prints `{annotations, skipped}`.

## Trying the whole pipeline without spending on an API

Start the fake LLM server, then point the translation at it:

```bash
cargo run --manifest-path packages/engine/Cargo.toml --example stub_llm -- --port 9911
```

```bash
OPENAI_API_KEY=stub uv run twinlex translate samples/scan/attention-scanned.pdf --out /tmp/try --model openai/stub --api-base http://127.0.0.1:9911/v1 --pages 1-2
```

`samples/` is gitignored and exists only on the owner's machine; any PDF works in its place.
