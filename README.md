# Twinlex PDF

Translates English and Japanese PDFs into Vietnamese while keeping the layout (two columns, formulas, figures,
tables). It runs on your machine and calls the LLM provider directly, with your own API key or a plan you already pay for:
there is no backend and no Twinlex account.

See it in 86 seconds (Vietnamese captions, music only):

https://github.com/user-attachments/assets/1ad9f0d6-534a-492b-893a-d27fcc9a2f26

<sub>The translation and the answers in the video were prepared in advance and the progress bar is sped up.
Paper shown: Christensen et al., [Direct Measurements of Smartphone Screen-Time](https://doi.org/10.1371/journal.pone.0165331),
PLOS ONE 2016, CC BY 4.0. Music: "Happy Beats / Business Moves Vol. 1" by [Sascha Ende](https://ende.app),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), cut to fit the video.</sub>

The translation and layout engine is [pdf2zh_next](https://github.com/PDFMathTranslate/PDFMathTranslate-next)
(BabelDOC). What this project adds is the Vietnamese layer:

- a glossary extracted and reviewed before translating;
- an optional review pass over the translation;
- a separate path for image-only pages (slides exported as images, photos, scans): the text is read by OCR (Apple
  Vision on macOS) and the translation is redrawn with the background colour, text colour, font and size taken from the
  image itself.

The reader app can also answer questions about the whole open book, including chapters not translated yet: the book is
indexed on your machine with a small search model (downloaded once, about 135 MB, from this repository's GitHub
Releases) and only the passages found are sent to your LLM provider.

There are two ways to use it: the `twinlex` command line (the core) and a side-by-side reader app for macOS,
Windows and Linux (`apps/desktop/`).

## Install

### Reader app, from an installer (no source code needed)

The installer carries the translation core, so the receiving machine needs no Python, uv or network (apart from the
calls to the LLM provider). The installers are not signed, so the operating system blocks the first launch:

- **macOS on Apple silicon (M1 or later), macOS 15 or later**: open the `.dmg`, drag Twinlex PDF into Applications,
  then open the app. If macOS says it cannot be opened, go to System Settings > Privacy & Security, scroll down, click
  Open Anyway next to the Twinlex PDF notice, then confirm Open. This is needed once. Or skip those steps by removing
  the quarantine flag from a terminal, then opening the app as usual:

  ```bash
  xattr -dr com.apple.quarantine "/Applications/Twinlex PDF.app"
  ```
- **Windows 10 or 11, 64-bit**: run the `…_x64-setup.exe` file. When the SmartScreen box "Windows protected your PC"
  appears, click More info, then Run anyway. The installer installs the app for the current account only and needs no
  administrator rights. Or skip the SmartScreen box by removing the download mark from the installer in PowerShell
  before running it (adjust the file name and folder):

  ```powershell
  Unblock-File "$HOME\Downloads\Twinlex PDF_0.4.0_x64-setup.exe"
  ```

- **Linux, x86_64 (Ubuntu 22.04 or later, Debian 12, Fedora 36 or later: glibc 2.35 or newer and WebKitGTK 4.1)**: the
  Releases page has two files, and no Python or uv is needed:
  - `Twinlex.PDF_<version>_amd64.AppImage`: one file that runs where it is. It needs FUSE 2 (`sudo apt install libfuse2` on
    Ubuntu 22.04, `libfuse2t64` on 24.04). Without FUSE, run it with `--appimage-extract-and-run`; the app updates itself
    in both ways of running it, but only while the file is writable and `APPIMAGE` names it.

    ```bash
    chmod +x Twinlex.PDF_*_amd64.AppImage
    ./Twinlex.PDF_*_amd64.AppImage            # or: ./Twinlex.PDF_*_amd64.AppImage --appimage-extract-and-run
    ```
  - `Twinlex.PDF_<version>_amd64.deb`: `sudo apt install ./Twinlex.PDF_*_amd64.deb`. A `.deb` install does not update
    itself (that would need root from inside the app): download the new `.deb` from Releases and install it again.

  Do not run the AppImage from its unpacked `squashfs-root` folder and expect updates: that tree never updates itself.
  The Linux builds are new: they were tested in virtual machines and with automated runs of the packaged app, not yet on
  every desktop. If the window stays blank (seen with WebKitGTK on some Wayland and NVIDIA setups), try starting the app
  with `WEBKIT_DISABLE_DMABUF_RENDERER=1`.

Then follow the welcome screen: choose a plan you already have or an API key, pick a provider and a model, and sign in or paste
your key (the app keeps it in a file only you can read). Which plans work, and what has not been tried yet, is in
[Use your own plan](docs/reader-app.md#use-your-own-plan). The `.env` file in [Configure](#configure) is for the command line. The app is described in [docs/reader-app.md](docs/reader-app.md).

### Command line

Needs Python 3.12 or 3.13 and [uv](https://docs.astral.sh/uv/). Runs on macOS and Linux (the command-line core; the
reader app has macOS, Windows and Linux builds).

```bash
uv tool install --from /path/to/twinlex/packages/core twinlex
```

Or run it inside the source tree with `uv run twinlex ...`.

The core calls every model provider through a second executable, `twinlex-gateway`, which this install does not include. Build
it once in the source tree (needs Node and [Bun](https://bun.com/); see
[docs/development.md](docs/development.md#setup)), and outside the source tree say where it is:

```bash
npm install && npm run build --workspace @twinlex/gateway
export TWINLEX_GATEWAY=/path/to/twinlex/packages/gateway/dist/twinlex-gateway
```

OCR needs nothing extra to install:

- Image-only pages use Apple Vision on macOS (built in) and RapidOCR elsewhere.
- Scanned PDFs are always OCRed with RapidOCR (no Tesseract or any other program).
- The first RapidOCR use downloads about 31 MB of OCR models into `~/.cache/twinlex/rapidocr`, so it needs the
  network once.
- `TWINLEX_IMAGE_OCR=vision|rapid` forces the engine that reads image pages (to try RapidOCR on a Mac).

## Configure

Copy `.env.example` to `.env` in the directory you run the command from, fill in your provider's key and choose a
model. Models are written `<provider>/<model>`, for example `openrouter/deepseek/deepseek-chat`, `anthropic/claude-sonnet-4-5`,
`gemini/gemini-2.5-pro`; `twinlex catalog` lists the providers. Every variable and its command-line override is listed in
[docs/cli.md](docs/cli.md#configuration).

Keys are read only from the environment and from `--env-file` (default `.env` in the current directory); no other `.env` is
loaded. Every provider key is redacted from `run.log`, stderr and the JSONL events.

## Quick usage

```bash
twinlex translate paper.pdf
```

The result goes to `paper-vi/`: `paper.vi.mono.pdf` (the Vietnamese PDF), the glossary used and why, the review log,
the run ledger, `run.log` and `result.json`.
Every file of that directory is described in [docs/file-formats.md](docs/file-formats.md).

```bash
twinlex translate book.pdf --out book-vi --pages 21-42            # chapter 1
twinlex translate book.pdf --out book-vi --pages 43-62 --append   # add chapter 2 to the same translation
twinlex check --env-file .env                                      # test the configuration and the connection
```

Typical time and cost (measured on 2026-11-20 with the default model `openrouter/deepseek/deepseek-chat`, QPS 8): the
16-page BERT paper takes about 5 minutes and 0.27 USD. `--no-review` cuts the cost almost in half. Details in
[docs/translation-runs.md](docs/translation-runs.md#typical-time-and-cost).

## Documentation

| Page | What it covers |
|---|---|
| [docs/cli.md](docs/cli.md) | Configuration variables, every command and option, `--progress-json`, `assist`, `check`, `annotate` |
| [docs/translation-runs.md](docs/translation-runs.md) | Resuming after a failure, long books translated in parts, Japanese sources, time and cost |
| [docs/file-formats.md](docs/file-formats.md) | The files of the output directory and the streams, with links to their JSON Schemas |
| [docs/reader-app.md](docs/reader-app.md) | The reader app: settings, using your own plan, library, translating, editing, highlights, shortcuts, limitations |
| [docs/architecture.md](docs/architecture.md) | Core, model gateway, desktop and contracts blocks, the pipeline stages, data flow, the place reserved for sync |
| [docs/development.md](docs/development.md) | Turbo commands, tests and shards, golden, lint and typecheck, code generation, building the core and installers, conventions |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to set up the development environment and submit a contribution |
| [SECURITY.md](SECURITY.md) | How to report security vulnerabilities |
| [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) | Community participation standards |
| [apps/desktop/README.md](apps/desktop/README.md) | The app's source layout, UI stack, contract with the core, security |
| [packages/gateway/README.md](packages/gateway/README.md) | The model gateway: its commands, HTTP interface, errors, provider table |
| [packages/contracts/README.md](packages/contracts/README.md) | The JSON Schemas and how types are generated from them |

## Status

Early stage, usable from the command line and through the reader app. Tested on two academic papers (Attention Is
All You Need, BERT) and a sample scan; real scanned books have not been tried.

- Image-only pages (slides exported as images, photos) on macOS are redrawn with Apple Vision: in a blind evaluation
  9/9 slide pages beat the OCR + BabelDOC path, at about 0.56 to 0.77 times the LLM cost and the same time (3 pages take
  about 45 to 75 s). Slanted text is drawn straight, and characters outside the Noto fonts become boxes.
- Scanned book pages dense with small text still go through the OCR path, because the redraw path lost on 3/4 pages
  (blind evaluation of 2026-11-20).
- Signing in to an account (Claude, ChatGPT, ...) and translating with it has only been tested against a fake server, not yet
  with a real account; see [Use your own plan](docs/reader-app.md#use-your-own-plan).
- Line breaks in the middle of words and shrunken text in some paragraphs are limitations of BabelDOC (Noto Serif is
  wider than Times, and it breaks lines per character); prompts cannot fix them.

## License

AGPL-3.0-or-later (see `LICENSE`), because BabelDOC is AGPL. It applies to the Python core, the model gateway and the app in
`apps/desktop/`. The licenses of the software inside the gateway's executable, with the full LGPL texts for the libraries Bun links,
ship next to it as `THIRD-PARTY-LICENSES.txt`.
