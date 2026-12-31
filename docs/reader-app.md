# Reader app

The macOS, Windows and Linux app in `apps/desktop/` (Tauri 2 + PDF.js + React) opens an English or Japanese PDF, translates
it with the `twinlex` core with a progress bar, then shows the original and translated pages side by side with
synchronised scrolling, contents, search, the glossary, and reopening of earlier translations. The app has no backend
and no Twinlex account: the model is chosen in Settings and paid with your own API key or
[a plan you already have](#use-your-own-plan); keys and sign-ins stay in files the app keeps on this machine.

Installing from an installer is in the [README](../README.md#install); running from source and building installers are
in [development.md](development.md#desktop-app). The source layout and the app's contract with the core are in
[apps/desktop/README.md](../apps/desktop/README.md).

The app's interface is in Vietnamese; this page names its buttons and screens in English translation.

## Settings

On first launch, the welcome screen walks through the steps below; afterwards they are changed in Settings (the button
in the left bar or on the reader's title bar, or Cmd+,). Settings has two groups: the app group applies each change at
once, the translation group applies only when you click Save:

- **Connection**: pick a provider and a model, and paste the key or sign in. The provider list can be searched and has three groups:
  plans you may already have, about 30 providers paid by API key (OpenRouter, OpenAI, Anthropic, Gemini, DeepSeek, Groq,
  Mistral...), and Other. Amazon Bedrock, Azure OpenAI, Google Vertex AI and Cloudflare show several boxes and say which are needed.
  The providers and the suggested models, with their price per million tokens, come from the
  core's `catalog` command (the list bundled with the model gateway); any model name can be typed instead, and "Save and list" asks
  the provider itself for the models it offers now, where it has such a list. **Other (OpenAI-compatible endpoint)** takes a base
  URL (usually ending in `/v1`), a model and an optional key, which fits Ollama or LM Studio. The app has no `.env`
  mode: a `.env` file is for developers on the [command line](cli.md#configuration). A user of an earlier version who had
  chosen a `.env` file is asked to enter the key once; nothing is read from or copied out of that file.

  The core's only source of configuration is the file passed as `--env-file` (the managed file below, or `/dev/null`,
  `NUL` on Windows, when none exists yet); the app removes from the core's environment every `*_API_KEY`, `*_API_BASE`,
  `*_BASE_URL`, `TWINLEX_*` and `UV_ENV_FILE` variable and those of cloud accounts (`AWS_*`, `GOOGLE_*`, `CLOUDFLARE_*`,
  `AZURE_OPENAI_*`, `HF_TOKEN`), so neither a `.env` file next to the PDF or at the repository root nor the machine's own settings can
  change where the key or the model is sent, or who pays.
- **Accounts**: sign in to and out of accounts (Claude, ChatGPT...); it takes effect at once, without Save. See
  [Use your own plan](#use-your-own-plan).
- **Model**: used for both the translation pass and the review pass, passed through `--model`. It is required and kept,
  with the provider and the base URL, in `settings.json` (never a key). The review and glossary models cannot be set
  in the app: use the command line.
- **Review**: off by default ([why](translation-runs.md#the-review-pass)); when off, the app passes `--no-review`.
- **Core path**: to make the app run the repository's code instead of the bundled core; see
  [development.md](development.md#installing-a-local-build).

"Save and check" and "Save and list" write the key before they run, because the key can only reach the core through
the file; every other change waits for Save, and closing Settings without Save drops it.

### Where the key is kept

The keys are in one file the app writes, `secrets/model.env`, in the app's config
directory (`~/Library/Application Support/com.twinlex.pdf/` on macOS, `~/.config/com.twinlex.pdf/` on Linux, or `$XDG_CONFIG_HOME/com.twinlex.pdf/` when that is set) or, on
Windows, its local (not roaming) data directory. The file is an ordinary env file, rebuilt in full on every save: the
keys of every provider you have used (so switching back does not mean typing again) and, for "Other", the base URL and
its own key variable. It is created `0600` inside a `0700` directory on macOS and Linux, and each save writes a new
file and renames it over the old one. Windows has no such permission bits; the file relies on the access rules the
local data directory inherits from the user profile.

The key never travels back to the interface: Rust reads the file only to keep the other keys when it rewrites it, and
tells the interface just which variables hold a key ("Key saved", plus a Remove key button). The webview is denied any
read of that directory (`fs:scope` in `src-tauri/capabilities/default.json`), the core receives the path (never the key)
on its command line, and its output is redacted as before. Saving or removing a key restarts the reading assistant so it
picks up the new key at once.

The tokens of signed-in accounts are in a second file in the same directory, `secrets/accounts.json`, also `0600`. Only the model gateway
(`twinlex-gateway`) opens it: the app and the core pass on its path, never its content, and the interface learns only which accounts are
signed in. The gateway renews the tokens there, one process at a time.

Know the limits of this choice: keys and tokens sit on disk in plain text protected only by file permissions (no OS keychain),
so a backup of your user data (Time Machine, a profile backup) can contain them, and any program running as you can read
them. If that is not acceptable, use the command line with your own `.env`.

With no model, no key or sign-in (or no base URL for "Other"), the Start translating
button is disabled and Settings says what is missing. The Rust side checks only whether a real key is present (ignoring
`#` lines and the placeholder value `DIEN-KEY`) or the account is signed in.

When no model was ever set up in the app, the welcome screen appears at start-up (a missing key or core after that is reported by
Settings and a notification instead). The left half shows a page of a sample paper with its translation, compared by dragging a bar.
In step 1, **Claude** or **ChatGPT** signs in, keeps the suggested model and goes on; **Gói khác** and **API key hoặc AI trên máy**
open the form (provider, model, key or sign-in, and Save and check as in Settings). Step 2 optionally translates page 1 of the
sample paper bundled with the app (CC BY 4.0), after showing the model, cost and time. It can be reopened from Settings.

## Use your own plan

A model can be paid in three ways: an API key (per use), the sign-in of an account, or a plan that gives its own key. The prefix of
the model name says which one is used, and the app never changes from one to another by itself.

**Tried with real accounts (2026-12-24):** Claude, and ChatGPT only briefly. The other sign-ins have only been tested against a fake server
on the machine.

Accounts you sign in to (Settings > Accounts, or while choosing the provider). The browser opens the provider's page; the tokens stay
[on this machine](#where-the-key-is-kept):

| Account | Models | Paid by | How it signs in |
|---|---|---|---|
| Claude | `claude/…` | The Claude plan | The way [Pi Roam](https://github.com/earendil-works/pi) does; see below |
| ChatGPT | `chatgpt/…` | The ChatGPT plan | Sign in with ChatGPT |
| Kimi Code | `kimi-code/…` | The Kimi plan | With the client id of the Kimi CLI |
| Meta Muse | `meta-muse/…` | The Meta plan | With the client id of the Muse Code CLI |
| SuperGrok / X Premium | `supergrok/…` | The xAI plan | With the client id of the Grok CLI |
| OpenRouter | `openrouter-account/…` | Per use, not a plan | Creates a lasting API key |

Plans that give their own key, entered like an API key: Kimi For Coding, OpenCode Go, Qwen Token Plan, Xiaomi Token Plan and GLM Coding
Plan. The provider's ordinary API key is not paid by the plan; the app links to the page about the right one.

**Claude** signs in as Pi Roam does, through the same library (pi-ai): with the client id of Claude Code, and `claude/…` calls carry its
request headers. Anthropic does not allow other apps to do this and may refuse the calls or block the account. On the one account tried
(2026-12-24) the calls counted towards the plan; Anthropic may bill them as paid extra usage instead. The app does not show this as a warning. A Claude API
key (`anthropic/…`) has none of these limits.

Meta, Kimi, GLM, Qwen, Xiaomi and OpenCode Go restrict their plans in their terms, mostly to coding tools or interactive use (read on
2026-12-24), so they may limit a plan used for translating. An API key paid per use is not affected.

Not offered: GitHub Copilot (needs GitHub's official SDK), the Codex sign-in (Sign in with ChatGPT takes its place) and Google AI Ultra
(needs a client that Google approved).

Twinlex does not use the Claude Code or Codex command-line programs: it neither runs nor installs them, and does not read their sign-ins.
Nothing has to be installed to sign in.

What is different with a plan:

- The app shows "uses the Claude plan" instead of an amount, and the Statistics screen counts those runs separately.
- When the quota is used up, or the sign-in has ended, the translation stops and says why. The finished part is kept: wait or sign in
  again and click Continue. After a used-up quota you can also choose another model in Settings and continue with that one; only the
  missing part is translated.
- Signing out deletes the tokens from this machine. Access given to the app is taken back on the provider's own page.

## Command lines the app runs

```text
twinlex translate <pdf> --progress-json --env-file <file or /dev/null> [--model M] [--pages P] [--no-review] [--ignore-cache]
twinlex translate <pdf> --progress-json --env-file <file or /dev/null> [--model M] [--no-review] --rebuild --out <translation dir>   # Rebuild
twinlex translate <pdf> --progress-json --env-file <file or /dev/null> [--model M] [--no-review] --append --pages <pages> --out <translation dir>   # Translate more
twinlex annotate <pdf> --notes <translation dir>/notes.json --side src|dst --out <file.pdf>                              # Export notes
```

The reading assistant runs `twinlex assist --stdio`; see [cli.md](cli.md#assist).

## Library and translating

- Main screens: the bar on the left (at the bottom in a narrow window) switches between Library, Notebook, Queue and
  Statistics, and holds Open PDF, quick search, Settings and the shortcut sheet.
- The Library is the first screen: a "Continue reading" block for the last document and a shelf of covers (built from
  page 1) of every document translated in or added to the app (translations made on the command line do not appear on
  their own). It has status filters, sorting (recently read, recently added, name; remembered) and a search by title or
  author that ignores accents and case. An item whose source file was moved offers to find the original file, and can be
  removed from the library (with Undo).
- Quick search (Cmd+K) finds documents, commands, and text inside the translated documents of the library (original and
  translation, ignoring accents); choosing a text result opens the document at that paragraph.
- The Notebook lists every highlight and note of every document, each leading back to its paragraph.
- **Opening.** Open a PDF (the Open PDF button, Cmd+O, or drag a file into the window) to open the reader; click
  Translate… → choose chapters (or type a page range) → Start. The Translate dialog always shows the estimated pages,
  time and money of that run; with nothing selected it translates the whole document. When it finishes the two panes
  open. The next time the same PDF is opened, the app finds the `<name>-vi/` directory next to it and opens both panes
  right away without calling the LLM, at the page you were reading.
- The Statistics screen shows cost per month and per pass, a model comparison and a table of figures, read from the
  `runs.jsonl` of the documents in the Library.
- Saving: "Save translation" (Cmd+S, or the button on the reader's title bar) writes a copy of the translated PDF where
  you choose, and warns when edits have not been rebuilt into it yet. The copy never overwrites the original or a
  translation the app is using.

### Long books

- The Translate dialog lists chapters (level 1, expandable to level-2 sections) from the source PDF's outline; each
  chapter is marked translated, partly translated or not translated. Select one or more chapters and/or type a page
  range and the button reads "Translate N pages", appending to the same translation (fully translated chapters are
  locked; a book without an outline has only the page field).
- The estimate uses factors measured on the parts of the same book already translated with the same model; without
  them, factors measured on BERT (0.27 USD and 5.1 minutes for 62 710 characters); image pages are a rough estimate. An
  unknown price shows "price unknown".
- In the translation pane, an untranslated page shows the original page with a "This chapter is not translated" band
  and a "Translate this chapter" button that opens the Translate dialog with that chapter selected.
- Appends in the queue carry the page range captured when queued; two pending appends for the same book are merged,
  and "Rebuild" queues after an append (an append does not rebuild old pages).
- "Translate the whole thing again" on a book translated in several parts translates again only the translated pages
  (with an estimate) and leaves the untranslated ones alone.

How appending works in the core is in [translation-runs.md](translation-runs.md#long-books-translated-in-parts).

### Several files and the queue

- Choosing several files in the Open dialog, or dragging several files, only adds them to the Library (status "not
  translated") without translating: every translation goes through the Translate dialog with its estimate. Select
  several documents in the Library and click Translate… to open the batch dialog (an estimate per document and in
  total).
- The queue has its own screen (with a small progress card in the left bar): the running document shows three steps (OCR when needed, extracting the glossary,
  translating and building the PDF; from 95% of the last step on, the text is translated and the line names what is being finished), the elapsed and remaining time, and the money spent against the estimate. Stop has
  to be clicked twice; a waiting document can be removed (with Undo).
- A failed or stopped document becomes an error card with the cause, the number of pages translated, Open Settings,
  View log and Retry. Retry runs the same choices again, and the core reuses what the previous run already translated,
  so nothing is paid twice. When the quota or the money ran out, or the key was refused, the button reads Continue; after a used-up quota or balance, a
  model chosen in Settings since then can finish the document.
- One core runs at a time; meanwhile other documents can still be opened and read. When done, a "Translation
  finished" notification shows the amount spent and an Open button, and a system notification is sent when the app is in
  the background (can be switched off in Settings). The queue is not kept after the app quits.

## Editing the translation

- Click a paragraph (or select text on the translated side) and choose "Edit translation". The dialog shows
  the source text and the raw translation with its placeholders (`{v1}`, `<style>` tags) as chips. Deleting a
  placeholder, changing a number or leaving it empty is reported immediately (naming exactly the missing or extra
  number) and saving is blocked (the same guard as the core).
- "Save and rebuild" (Cmd+Enter) saves, then rebuilds the PDF in the background; to edit several paragraphs, click "Save edit"
  on each, then rebuild once.
- A saved edit shows on the page at once, drawn over the old text (one font, formulas as plain characters) until the rebuilt PDF replaces it.
  Editing stays open during a rebuild; edits saved meanwhile wait for the next one, and "Save and rebuild" queues it. Editing is locked only
  while the document is being translated.
- The Glossary tab edits the translation column in place, adds new terms, or reverts to pass 0's version.
- The status button on the title bar shows "Rebuild · N"; click it to preview the old → new list (unselect an item to
  cancel that edit) with an estimate, then build the PDF from the translation memory plus the edits (only paragraphs
  containing an edited term call the LLM), reopening at the page you were reading.
- If a rebuild fails or is cancelled, the old version stays intact. An edit the core refused gets a wavy underline on
  the page, the status button shows "N edits refused", and the paragraph card gives the reason with Edit again or Drop edit.
- While another file is translating, a rebuild jumps to the front of the queue. Edits survive Translate again, even
  with another model.

What the core does with the edits is in [cli.md](cli.md#--rebuild) and [file-formats.md](file-formats.md#overridesjson).

## Highlights, notes and the sidebar

- Clicking a paragraph on either side opens its card: the translation, your note, the glossary terms it contains and the
  original, with four highlight colours (yellow key point, blue needs review, red wrong translation, green memo), Note,
  Explain, Ask AI and Edit translation. Note and Explain open inside the card, and words selected inside the card are
  what Explain and Ask AI use. While the card only shows the paragraph, clicking outside or scrolling closes it; while a
  note is being typed or an answer is shown, only Esc or ✕ do. In a narrow window the card is a drawer from the bottom.
- Selecting text on a page shows a small floating bar with the same colours, Note, Explain, Ask (and Edit translation on
  the translated side). On the bar and on the card, H highlights with the colour used last, N opens the note, E explains.
- With both panes shown, the paragraph under the pointer (or the one clicked) is lit on both sides and joined by a thin
  line. A one-time hint says that paragraphs can be clicked.
- Selected or highlighted text also lights the matching sentence on the other side. Sentences are paired in order, so when a
  paragraph and its translation do not have the same number of sentences, the whole paragraph is lit instead.
- Clicking a highlight opens the card of its paragraph, working on that highlight: change its colour, edit the note
  (Cmd+Enter saves) or remove it (with Undo).
- The reader's title bar switches between original, both and translation. The sidebar (icon column, Cmd+\\) has Contents, Search, Pages (thumbnails with dots in highlight colours), Translation
  (needs checking, review pass, cost per pass), Glossary, Notes (filter by colour; "Export PDF": choose the original or
  the translation and where to save, and the core writes a PDF with highlights in the right colours and notes as
  annotations to open in Preview) and Ask AI.
- Ask AI is one conversation per document, saved in `chat.json` next to the translation. Answers stream in and are
  always shown in full; Stop keeps the part already received, and an answer that failed is not saved. A long
  conversation scrolls on its own while an answer arrives, with a button to jump back to the end. The input box stays
  locked while the history is loading, and for good when `chat.json` cannot be read (the file is never overwritten).
- Above the input box, "Đoạn này | Cả sách" sets what a question is about. "Đoạn này" (the default, and what a quote
  attached from the page switches back to) answers from the attached paragraph and the document summary. "Cả sách"
  searches the whole book on every question, including pages not translated yet:
  - the first such question builds the book's search index on the machine (`book-index/`, see
    [file formats](file-formats.md#book-index)); the first time ever it also downloads the small search model. A
    progress bar with "Hủy" shows meanwhile; nothing of the book is sent anywhere to build it;
  - a card shows the search, then "Đã đọc N đoạn ở tr. …", and how many scanned pages could not be searched yet;
  - the answer cites excerpts as `[tr.51]` buttons: one jumps to the paragraph on both panes, or to the page when the
    page has no translated paragraph. Cited pages that are not translated yet are listed under the answer as
    "tr. 51 · chưa dịch" with "Dịch chương này", which opens the Translate dialog (with its cost estimate) on that page;
  - when the excerpts found do not answer the question, the assistant says so instead of guessing;
  - the question goes through the model chosen in Settings twice (a short call that turns it into a search query in
    the book's language, then the answer), and the cost shown is the sum.
  The book must have been opened from its original PDF (directly or from the library) so the app knows which PDF to
  search; otherwise the question is refused with a message saying so.

## First downloads

The app does not carry everything a translation needs, which keeps the installer small. The first translation downloads what is missing
and shows it in the running card; each part is downloaded once.

| What | When | Size | From (second address if the first fails) | Folder |
|---|---|---:|---|---|
| Layout model | First translation | 75 MB | Hugging Face (ModelScope) | `~/.cache/babeldoc/models` |
| OCR models | First scan; on Windows and Linux the first translation, unless reading text in figures is off | 31 MB | PyPI (ModelScope) | `~/.cache/twinlex/rapidocr` |
| Japanese fonts | First Japanese document, or an English one with rare kanji | 27 MB | GitHub (Hugging Face) | `~/.cache/babeldoc/fonts` |
| Search model | First question about a whole book | 135 MB | GitHub | `~/.cache/twinlex/embed` |

- These hosts receive a plain request for a file, never anything about the document.
- Every file is checked against a hash written in the app. A wrong or broken file is refused.
- Downloads come before the first call to the AI, so a run that fails here has cost nothing. Press "Thử lại" once the network is back.
- Without network, the error message lists the files to download by hand and the folder to put them in.

## Shortcuts

On Windows use Ctrl instead of Cmd; the reference sheet opens with Cmd+/ or ?.

Cmd+O open, Cmd+, Settings, Cmd+K quick search, Cmd+S save the translation, Cmd+F search, Cmd+G and Cmd+Shift+G next and previous result, Cmd+= and Cmd+- zoom, Cmd+0
fit width, Cmd+\\ sidebar, ← → Space turn pages, F Focus mode (Esc leaves). Viewing one side only and how single-key
shortcuts behave while typing are in [apps/desktop/README.md](../apps/desktop/README.md#shortcuts).

## Current limitations

- The installers are not signed (see [README](../README.md#install) for the first-launch steps);
  `apps/desktop/scripts/install-local.sh` installs only on the machine that built it.
- Keys and account tokens sit in plain-text files, as with the command line; the Keychain is not used yet.
- Only Claude and ChatGPT have been tried with a real account ([Use your own plan](#use-your-own-plan)).
- A translation written with `--out` to a directory that is not next to the source PDF can be reopened only through the
  library.
- Searching Vietnamese text can be off by a few results compared with counting by hand, because BabelDOC breaks lines
  inside words (a known limitation, see the [README status](../README.md#status)).
- Scrolling very fast through a long document (300 pages) pushes WebKit's memory to about 0.7 GB (measured on
  2026-11-20).
