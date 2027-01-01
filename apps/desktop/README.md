# Twinlex PDF: side-by-side reader

The macOS, Windows and Linux app. It draws its interface with [GPUI Kit](https://github.com/longbridge/gpui-kit) and the pages with MuPDF,
in one process and one language. It reads and writes the files of versions 0.1 to 0.4, which were built with Tauri, in the same places; that
code is at the tag `last-tauri`.

What the app does is described in [docs/reader-app.md](../../docs/reader-app.md). Everything that needs no window (running the core, the
assistant, accounts, files) is in [packages/desktop-core](../../packages/desktop-core).

Buttons, fields, switchers and dialogs come from `src/ui.rs`, which gives the controls of GPUI Kit the look of the app; colours and fonts are in
`src/theme.rs`. Do not style a control of the kit in a screen.

## Layout of `src/`

| Path | What it holds |
|---|---|
| `startup.rs`, `state.rs`, `saver.rs`, `inbox.rs` | Opening the app; what all screens share; files written in order and before the app quits; messages from threads |
| `shell/`, `actions.rs`, `palette/`, `toasts.rs`, `theme.rs` | The window, the sidebar, settings, keys and menus, quick search, messages |
| `reader/` | The two panes, scrolling together, the sidebar of a document, cards and marks on a page |
| `notes/`, `notebook/` | Highlights and notes, and the list of all of them |
| `edits/` | Changing a translation and building its PDF again |
| `assistant/`, `safe_markdown.rs` | Explaining, asking about a passage or the whole book; text from a model shown without its HTML and links |
| `library/`, `stats/`, `queue/`, `translate/` | The shelf, the figures, the jobs, the dialogs that start a translation |
| `models/`, `onboarding/` | Provider, model, key and accounts; the welcome screen |
| `update/` | Finding, checking and installing a new version |
| `tests/` | The app in a window without a screen, with a core and a gateway made of shell scripts |

## Commands

```bash
cargo run                                       # its own data, apart from the installed app (com.twinlex.pdf.dev)
cargo test --lib                                # under a minute
cargo test --lib published_package -- --ignored # downloads the released package and puts it in the place of an app
cargo clippy --all-targets -- -D warnings
cargo run --example screenshot -- DIR [PDF] [--notes | --edits | --chat | --library | --start | --update | --memory]   # pictures, no window
cargo install cargo-packager --version 0.11.8 --locked
cargo packager --release --formats app,dmg      # needs the core: uv run python tools/build-core/build-core.py at the root
hdiutil convert IN.dmg -format ULMO -o OUT.dmg  # a quarter smaller, as CI does it
```

## Updates

The app reads the `latest.json` of the newest Release, the one versions 0.1 to 0.4 read too, and refuses a package whose signature is not of the release key or was
made for another version. So packages are signed with `tauri signer sign --app-version X.Y.Z`, the only thing used of Tauri; `build.yml` does it. Nothing is
downloaded or installed before a button is pressed. To try an update with a debug build, serve a list on this machine and set
`TWINLEX_UPDATE_LIST` and `TWINLEX_UPDATE_KEY`.

`cargo packager` must build the app once for each format (`before-each-package-command`): the executable learns at compile time which kind of
package it is in, which decides where its core is and how it is updated.

## Contract with the core

The app runs the core as a child process. `packages/desktop-core/src/core_locator.rs` picks it: a path set by hand in Settings, then the core
bundled in the app, then the repository's (debug builds only: `packages/engine` when it has been built, else `uv run`), then an install on PATH. It must have `--progress-json`, `assist` and
`annotate`. The command lines are in [docs/reader-app.md](../../docs/reader-app.md#command-lines-the-app-runs).

- Every variable that could change where a key goes or who pays is removed from the environment of the child (`scrub_core_env` in
  `translate.rs`), and `--env-file` is always passed. `TWINLEX_ACCOUNTS_FILE` is then set to the app's own token file.
- The core prints one JSON value per line: [`--progress-json`](../../docs/cli.md#--progress-json) for a translation,
  [`assist`](../../docs/cli.md#assist) for the assistant. The shapes are in `packages/contracts/schema/`.
- An `error` event may carry a `code` (`auth`, `plan_limit`, `billing`, `gateway`, `network`, `rate_limit`...). The app explains the error by
  that code first and by its text only without one. It never changes the model or falls back to a key by itself.
- One translation runs at a time. Each is a job with an id, and events of a job that no longer runs are dropped. The queue is not kept after
  the app quits.
- Rebuild and append accept only a known, finished translation directory. Two waiting append jobs of a document are merged, unless both
  translate pages again in different modes; a rebuild is never merged into an append.
- The assistant starts with the first question. If its process dies, the questions waiting for it end with code `interrupted` and it is
  started again after 0.5, 1 and 2 seconds; the fourth death within a minute stops that. The limits on questions are in `assist.rs`.

## Security

- **Files next to a translation** are written only by `packages/desktop-core/src/sidecar_files.rs`: fixed file names, typed data, a limit of
  8 MB, a temporary file and a rename. A broken file is reported and not repaired; saving over it keeps the old one as
  `<name>.hong-<seconds>-<n>.bak`.
- **A translation directory** is accepted only when the app has seen it in this session or it is in the library, and its `result.json` says
  that the translation ended well. Paths are compared in canonical form, so symlinks and `..` cannot get around it.
- **Copies and exports** never overwrite an original or a translation (`save_copy.rs`, `export_notes.rs`).
- **Keys and account tokens** are in one directory of the app that only its user can read. `model_config.rs` writes the keys, and only the
  model gateway writes the tokens. The interface gets names of variables and states of accounts, never a value. Where they are and the limits
  of this are in [docs/reader-app.md](../../docs/reader-app.md#where-the-key-is-kept).
- **Text from a model** goes through `safe_markdown.rs`: no HTML, and links and images are shown as text.
