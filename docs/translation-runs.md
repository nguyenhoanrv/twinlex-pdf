# Translation runs

How a run behaves beyond its options: resuming after a failure, translating a long book in parts, Japanese sources,
and what a run typically costs. Options are in [cli.md](cli.md); the files named here are in
[file-formats.md](file-formats.md).

## Resuming after a failure or a cancel

While a run is going, the paragraphs already translated (after review and the guard), the summary and the glossary
blocks already extracted by pass 0 are written progressively to `.resume.json` in the output directory, together with
the run's fingerprint: the sha256 of the PDF, the pages, the domain table or the `--glossary` table, the book's
glossary, `glossary-user.csv`, the three models, the review pass, the version.

- A run that fails or is cancelled keeps this file. The next run with the same fingerprint (including with hand edits
  and when appending chapter by chapter) takes those paragraphs and blocks instead of calling the LLM.
- Failed model calls end a run in two ways. When no call can succeed any more (the plan's quota or the money ran out, the key or
  sign-in was refused, the model gateway cannot run), it stops at once. When requests failed after their retries (no network, an
  outage, a rate limit) and paragraphs were left untranslated, it goes on, keeps what it can translate, and ends as an error. A failure that a
  later request made up for does not count, nor does a paragraph the provider refuses for its content: that one keeps its original text.
  `error_code` in `result.json` says which failure it was.
- After such a run the next one may use other models: it keeps the finished paragraphs and glossary blocks, and the new models translate only the rest. `models` in
  `result.json` then lists every model that worked on the translation. After a cancel or an error of another kind, other models count as a
  different fingerprint, unless the unfinished work already comes from several models.
- A different fingerprint, or `--ignore-cache` ("Translate again from scratch" in the app), drops the file.
- A run that finishes deletes it.

A failed or cancelled retranslation leaves the PDF and the `result.json` of the good translation as they were; its own result goes to
`last-run.json`.

## Long books translated in parts

Translating a whole book of a few hundred pages at once costs about 8 USD and many hours; usually only a few chapters
need reading. `translate --append` adds some pages to the same translation of the whole book:

```bash
twinlex translate book.pdf --out book-vi --pages 21-42            # chapter 1 (first time: a normal translation with a page range)
twinlex translate book.pdf --out book-vi --pages 43-62 --append   # add chapter 2 to the same translation
```

Each append runs the existing pipeline on the new pages in a temporary directory next to `--out`, then:

1. splices those pages into the Vietnamese PDF of the whole book (the page content is replaced in place, so
   the PDF outline does not change), then merges fonts so the file does not grow with every splice. BabelDOC gets a copy
   of the source in which the other pages are empty, since it works through every page it is given;
2. merges the paragraph map, the translation memory and the glossary;
3. swaps the files atomically.

If it fails or is cancelled midway, every old file stays intact (the failed run is written to `last-run.json`). The
splicing is in `packages/core/src/twinlex/book.py` and `splice.py`.

- **The new pages are exactly the untranslated pages** in `--pages`: translated pages are never translated again,
  including the boundary page between two parts. A paragraph that straddles the edge between two parts is translated as
  two separate paragraphs, one on each side. The same page is typeset slightly differently when translated with a
  different set of pages (BabelDOC picks font sizes from statistics of the whole page set), so the text of an append is
  not line-for-line identical to a single translation; pages not translated again keep every byte of their content.
- **Only the new pages call the LLM.** The whole old translation memory is loaded, so repeated text (running headers,
  footers) reuses the existing translation. The glossary grows: terms of the new pages are extracted and merged;
  existing rows keep their translation. Paragraph and glossary edits waiting for a rebuild keep waiting
  (`glossary-user.applied.json` does not change); they apply to the new pages immediately.
- **Checks before running**: `--out` must hold a good translation with `translations.json` and `paragraphs.json` (a
  translation made before those two files existed is refused, with a message to translate again); the PDF must be the
  same book (same path, page count and `source_sha256`); `paragraphs.json` and `result.json` must have the same
  `book_rev`; and at least one new page must remain. Temporary directories `.<out>.append-*` or `.<out>.rebuild-*` left
  over from a hard kill are cleaned up at the start. The Rust engine also refuses, before any LLM call, when a paragraph
  whose hand edit was taken back has no machine translation yet: rebuild first. A rebuild checks the page count and
  `source_sha256` too.
- **Answers that do not come** are handled as in a first translation (Rust engine): a failed request that a later one made
  up for does not count; a paragraph the model finally refuses or cuts off keeps its former translation, or its source
  text when it is new, and is reported; a paragraph or a contents page without an answer because the provider failed ends
  the run with an error, and the old translation stays as it was.
- **`result.json` of a book**: `pages` is the normalised string of every translated page (`"21-62"`; `null` is the
  whole book), `segments` lists the parts `{pages, model, finished_at, translate_s, setup_s, glossary_usd,
  translate_usd}` (USD is `null` when the price is unknown or a plan paid; the app uses them for estimates), `source_sha256`,
  `book_rev` (incremented on every commit, also stored in `paragraphs.json`) and `appended` (the pages of the append
  that just finished). An old translation without `segments` counts as a single part. `translations.json` records the
  model of the latest append.
- **Translating pages again** (`--append --retranslate reuse|fresh`): see [below](#translating-pages-again).
- **Limits**: if the app or the machine is hard-killed (SIGKILL) exactly while the core is swapping files, the files
  may come from different commits; `book_rev` detects it (the next append fails, the app shows a warning) but does not
  repair it: rebuild. Scanned PDFs are OCRed as a whole on every append. The pipeline currently does not keep the links
  of the source PDF (an existing limitation, not caused by splicing).

### Translating pages again

`--append --retranslate MODE` also runs the already translated pages of `--pages` through the same splice, so one run can
add new pages and redo old ones:

```bash
twinlex translate book.pdf --out book-vi --pages 5-8 --append --retranslate reuse    # redo the contents pages after a layout fix
twinlex translate book.pdf --out book-vi --pages 5-8,63-80 --append --retranslate fresh
```

- `reuse` takes every paragraph from the translation memory and only lays the pages out again: near zero cost. A
  paragraph whose text is cut differently by the new layout misses the memory and calls the LLM, and so does a
  paragraph containing a glossary term the user changed since the last rebuild (replaying it would keep the old term).
  Entries of a contents page that was not detected before are new text too: one batched request.
- `fresh` first forgets the memory entries found on those pages, so their paragraphs call the LLM again. An entry that
  also appears on a page outside the run (a running header, a repeated sentence) is kept, so the pages not translated
  again stay consistent with it; so is the machine translation of a paragraph with a hand edit.
- Both modes: paragraph and glossary edits (`overrides.json`, `glossary-user.json`) still win; glossary extraction
  (pass 0) only reads the new pages, and with no new page the book glossary is used unchanged. The redo pages are
  replaced as a whole; highlights and notes on them are bound again by text, and those whose text changed are marked
  for review.
- `result.json` records `retranslated` (the redo pages) and `retranslate_mode`. A run with no new page adds no entry
  to `segments` and leaves `appended` unset.

## Japanese sources

The core translates technical Japanese PDFs with **horizontal text** into Vietnamese. Vertical text, manga,
re-laid-out furigana, and Chinese or other source languages are not supported.

- **Detection.** Nothing to choose: `--source-lang auto` (the default) detects the language from the PDF's text by its
  share of kana and kanji (kana ≥ 5% and kana + kanji ≥ 20% of the characters means Japanese; fewer than 200 characters
  is not enough evidence). A scan gets a quick OCR of its first pages; if that gives too little text, the core stops and
  asks for `--source-lang en` or `ja`. The code is `packages/core/src/twinlex/source_lang.py`.
- **Recorded language.** The language is written to `result.json` (`source_lang`), `translations.json` and
  `runs.jsonl`. Rebuild and append always use the language of the existing translation (passing a different flag
  fails); an old translation without the key is English.
- **Translation rules** (prompt `packages/core/src/twinlex/prompts/system-vi.ja.txt`): person names are written
  in the romaji found in the document (otherwise Hepburn, with the original characters in brackets the first time);
  company and product names use their official Latin form; katakana and kanji terms are translated into the usual
  Vietnamese term, with the English original in brackets the first time; references stay verbatim; short headings such
  as 概要 and はじめに are translated. The Japanese→Vietnamese domain table is
  `packages/core/src/twinlex/data/ai-vi.ja.csv`.
- **Line-break spaces.** BabelDOC inserts a space at every line break, including between two Japanese characters. The
  proxy handles it: the text sent to the LLM has stray spaces between two CJK characters removed, and terms that
  straddle a line break are added to the request's glossary section (the translation memory key, `review.jsonl` and
  `paragraphs.json` still follow the text BabelDOC sent).
- **Review length check.** The review pass compares the length of the edit with the draft, not with the source: the
  Vietnamese text is 1.8 to 2.4 times as long as the Japanese.
- **OCR.** Japanese scans use the same RapidOCR PP-OCRv6 (`--source-lang ja` or detected): body pages at 200 dpi read
  about 99% of characters correctly; 目次 contents pages need a 300 dpi image (at 200 dpi leaders and page numbers are
  missed).

## Typical time and cost

Measured on 2026-11-20 with the default model `openrouter/deepseek/deepseek-chat`, QPS 8: the 16-page BERT paper takes
about 5 minutes and 0.27 USD, of which the draft translation pass is about 0.10 USD, the review pass about 0.13 USD and
pass 0 about 0.04 USD. With the old configuration (QPS 4, pass 0 sequential) the same paper took about 16 minutes and
0.30 USD. Time depends on the provider's load; cost comes mostly from the translation and review passes, and
`--no-review` almost halves it.

These times are from before batches were merged into fewer calls.

### The review pass

The review pass reads every translated paragraph again with a second LLM call. Measured on 2026-12-24 with Claude Haiku
5.5 without thinking, as a stand-in for a cheap model, QPS 6, the glossary made beforehand:

| 16-page BERT paper | LLM calls | Input tokens | Output tokens | Translation time |
|---|---|---|---|---|
| Before, with review | 214 | 712,000 | 96,000 | 134 s |
| Merged batches, with review | 91 | 399,000 | 98,000 | 95 s |
| Merged batches, no review | 43 | 139,000 | 43,000 | 52 s |

In two runs the review changed 43 paragraphs out of 726. 32 of them were references put back to English, which now
happens without an LLM call. In a blind comparison of the other 11, the change was better in 6, worse in 1 and made no
difference in 4. So it is off by default in the app, and worth turning on for a document where a single wrong sentence
matters. Merging batches made no difference that the same comparison could tell from two runs of the old version.

### Time and memory on the machine

What remains when the LLM answers at once, measured on 2026-12-24 with the fake LLM server on a 10-core Apple Silicon
Mac (whole run, `--ignore-cache`; peak memory of all processes together):

| Document | Time | Peak memory |
|---|---|---|
| BERT, 16 pages | 35 s | 1.2 GB |
| First 60 pages of a 634-page book | 61 s | 1.9 GB |

The layout model is loaded once per run and released before the long wait for the LLM. On macOS its compiled form is kept
between runs ([file-formats.md](file-formats.md)).

Costs come from the price OpenRouter, or a self-chosen server that reports one, returns with each call; for other providers they are
worked out from the prices in the gateway's catalog. A model with no price there has the cost `null`, and so has every call paid by a
plan (`billing` is then `plan`).
