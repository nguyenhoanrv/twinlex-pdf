# Twinlex PDF

**English** · [Tiếng Việt](README.vi.md)

**Read English and Japanese PDFs in Vietnamese, side by side with the original.** The translation keeps the original
layout, including two columns, formulas, figures and tables. Available for macOS, Windows and Linux.

**[⬇ Download the latest version](https://github.com/nguyenhoanrv/twinlex-pdf/releases/latest)** · [Install](#install) · [Getting started](#getting-started) · [Command line](#command-line) · [Development](#development)

https://github.com/user-attachments/assets/b25ef4f9-a1c3-4414-a1a1-d0774e05dbc5

<sub>88 seconds, Vietnamese captions, music only. The translation and the answers in the video were prepared in advance,
the progress bar is sped up and the sign-in step is skipped.
Paper shown: Christensen et al., [Direct Measurements of Smartphone Screen-Time](https://doi.org/10.1371/journal.pone.0165331),
PLOS ONE 2016, CC BY 4.0. Music: "Happy Beats / Business Moves Vol. 1" by [Sascha Ende](https://ende.app),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), cut to fit the video.</sub>

## Features

- **Side-by-side reading**: the original and the translation scroll together, with contents, search, highlights and notes.
- **Original layout**: the translated PDF looks like the source.
- **Consistent terminology**: a glossary is built before translating, and you can edit it.
- **Editable translation**: change any paragraph and rebuild the PDF.
- **Long books**: translate a few chapters now and the rest later.
- **Scans and slides**: image-only pages are read with OCR and translated too.
- **Ask AI**: ask about a paragraph or the whole book, and get answers that cite page numbers.
- **Private**: no Twinlex account and no Twinlex server. Your text goes directly to the AI provider you choose.

The app is free. Translation runs on an AI service of your choice, so you need either an **API key** (billed by usage) or
a **plan you already have**, such as ChatGPT or Claude.

## Install

Download the file for your computer from the [latest release](https://github.com/nguyenhoanrv/twinlex-pdf/releases/latest).
No Python or other tools are required.

| Your computer | File to download |
|---|---|
| Mac with Apple silicon (M1 or later), macOS 15 or later | `…_aarch64.dmg` |
| Windows 10 or 11, 64-bit | `…_x64-setup.exe` |
| Ubuntu or Debian, x86_64 | `…_amd64.deb` |
| Other Linux, x86_64 | `…_amd64.AppImage` |

The installers are not code-signed, so your system shows a warning the first time. This is expected.

### macOS

1. Open the `.dmg` and drag **Twinlex PDF** into **Applications**.
2. Open the app. macOS will say it cannot be opened.
3. Go to **System Settings > Privacy & Security**, scroll down, click **Open Anyway**, then confirm with **Open**. You
   only need to do this once.

<details>
<summary>Alternative: one terminal command instead of step 3</summary>

```bash
xattr -dr com.apple.quarantine "/Applications/Twinlex PDF.app"
```

</details>

### Windows

1. Run the `…_x64-setup.exe` file.
2. When "Windows protected your PC" appears, click **More info**, then **Run anyway**.

The app is installed for your account only, so no administrator rights are needed.

<details>
<summary>Alternative: skip the warning with PowerShell</summary>

Run this before opening the installer (adjust the folder if needed):

```powershell
Unblock-File "$HOME\Downloads\Twinlex.PDF_*_x64-setup.exe"
```

</details>

### Linux

Requires glibc 2.35 or newer (Ubuntu 22.04 or later, Debian 12, Fedora 36 or later). Versions up to 0.4 also need WebKitGTK 4.1, later
ones a Vulkan driver.

**Ubuntu / Debian (`.deb`)**

Run it from the folder that holds the download; apt reports `Unsupported file` when the path does not match a file.

```bash
cd ~/Downloads
sudo apt install ./Twinlex.PDF_*_amd64.deb
```

The `.deb` install updates itself from version 0.4.6: press the update button and type your administrator password. From an
older version, download the new `.deb` and install it once by hand.

**Any distribution (`.AppImage`)**

```bash
chmod +x Twinlex.PDF_*_amd64.AppImage
./Twinlex.PDF_*_amd64.AppImage
```

<details>
<summary>Linux troubleshooting</summary>

- The AppImage needs FUSE 2 (`sudo apt install libfuse2` on Ubuntu 22.04, `libfuse2t64` on 24.04). Without FUSE, add
  `--appimage-extract-and-run` to the command.
- The AppImage updates itself only while the file is writable. An unpacked `squashfs-root` folder never updates itself.
- Blank window in versions up to 0.4 (seen on some Wayland and NVIDIA setups): start the app with `WEBKIT_DISABLE_DMABUF_RENDERER=1`.
- The Linux builds are new. They have been tested in virtual machines and automated runs, but not on every desktop.

</details>

## Getting started

The app's interface is in Vietnamese, so button names are shown below exactly as they appear.

1. **Connect an AI service.** On the welcome screen, press **Claude** or **ChatGPT** to sign in with your subscription.
   For another plan or an API key, choose **Gói khác** or **API key hoặc AI trên máy**, fill in the form and click
   **Lưu và kiểm tra** (Save and check). You can then translate page 1 of a sample paper to check the quality.
2. **Open a PDF.** Click **Mở PDF** (Open PDF), or drag a file into the window.
3. **Translate.** Click **Dịch…** (Translate) and choose chapters or pages, or leave the selection empty to translate the
   whole document. Check the estimated time and cost, then start.
4. **Read.** The original and the translation appear side by side.

For settings, editing, highlights and shortcuts, see [docs/reader-app.md](docs/reader-app.md).

## Status

Early stage. Tested on two academic papers (Attention Is All You Need, BERT) and a sample scan, but not yet on real
scanned books.

- On macOS, image-only pages (slides exported as images, photos) are redrawn using Apple Vision. In a blind evaluation,
  all 9 slide pages came out better than through the OCR + BabelDOC path, at about 0.56 to 0.77 times the LLM cost and in
  the same time (about 45 to 75 s for 3 pages). Slanted text is drawn straight, and characters missing from the Noto
  fonts appear as boxes.
- Scanned book pages dense with small text still use the OCR path, because redrawing did worse on 3 of 4 pages (blind
  evaluation of 2026-11-20).
- Among account sign-ins, only Claude and ChatGPT (briefly) have been tried with real accounts. The others have only been
  tested against a fake server.
- Some paragraphs have shrunken text and, in versions up to 0.4, line breaks in the middle of words. These come from BabelDOC (Noto Serif is wider
  than Times, and lines break between characters), and prompts cannot fix them.

---

The rest of this page is for command-line users and developers.

## Command line

The `twinlex` command is the core of the app and can be used on its own on macOS and Linux. It needs Python 3.12 or 3.13
and [uv](https://docs.astral.sh/uv/).

### Install from source

```bash
uv tool install --from /path/to/twinlex/packages/core twinlex
```

Or run it inside the source tree with `uv run twinlex ...`.

The core calls every model provider through a second executable, `twinlex-gateway`, which this install does not include.
Build it once in the source tree (needs Node and [Bun](https://bun.com/); see
[docs/development.md](docs/development.md#setup)). Outside the source tree, tell the core where it is:

```bash
npm install && npm run build --workspace @twinlex/gateway
export TWINLEX_GATEWAY=/path/to/twinlex/packages/gateway/dist/twinlex-gateway
```

OCR needs nothing extra to install:

- Image-only pages use Apple Vision on macOS (built in) and RapidOCR elsewhere.
- Scanned PDFs are always OCRed with RapidOCR (no Tesseract or any other program).
- The first translation downloads the layout model (75 MB), and when they are needed the
  OCR models (31 MB) and Japanese fonts (27 MB). See [First downloads](docs/reader-app.md#first-downloads).
- `TWINLEX_IMAGE_OCR=vision|rapid` forces the engine that reads image pages (to try RapidOCR on a Mac).

### Configure

Copy `.env.example` to `.env` in the directory you run the command from, fill in your provider's key and choose a
model. Models are written `<provider>/<model>`, for example `openrouter/deepseek/deepseek-chat`, `anthropic/claude-sonnet-4-5`,
`gemini/gemini-2.5-pro`; `twinlex catalog` lists the providers. Every variable and its command-line override is listed in
[docs/cli.md](docs/cli.md#configuration). The app does not use `.env`: it has its own Settings screen.

Keys are read only from the environment and from `--env-file` (default `.env` in the current directory); no other `.env` is
loaded. Every provider key is redacted from `run.log`, stderr and the JSONL events.

### Usage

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

Time and cost are covered in [docs/translation-runs.md](docs/translation-runs.md#typical-time-and-cost).

## Development

The repository is a monorepo: the Rust engine (`packages/engine`), the Python core (`packages/core`), the model gateway (`packages/gateway`), the shared
schemas (`packages/contracts`) and the desktop app (`apps/desktop`, Rust with GPUI Kit and MuPDF). The translation and layout
engine is [pdf2zh_next](https://github.com/PDFMathTranslate/PDFMathTranslate-next) (BabelDOC); this project adds the
Vietnamese layer on top. Start with [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/development.md](docs/development.md).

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
| [apps/desktop/README.md](apps/desktop/README.md) | The app's source layout, commands, contract with the core, security |
| [packages/gateway/README.md](packages/gateway/README.md) | The model gateway: its commands, HTTP interface, errors, provider table |
| [packages/contracts/README.md](packages/contracts/README.md) | The JSON Schemas and how types are generated from them |

## License

AGPL-3.0-or-later (see `LICENSE`), because BabelDOC is AGPL. It applies to the Python core, the model gateway and the app in
`apps/desktop/`. The licenses of the software inside the gateway's executable, with the full LGPL texts for the libraries Bun links,
ship next to it as `THIRD-PARTY-LICENSES.txt`.
