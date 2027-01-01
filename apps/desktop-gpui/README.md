# Twinlex PDF without a web view

The app that will take the place of `apps/desktop` (Tauri, React, PDF.js). It draws its interface with [GPUI Kit](https://github.com/longbridge/gpui-kit) and the pages
with MuPDF, in one process and one language. It reads and writes the same files in the same places as the released app, so either can be
opened after the other; do not run both at once. It is not released yet.

What the app does is described in [docs/reader-app.md](../../docs/reader-app.md). Everything that needs no window (running the core, the
assistant, accounts, files) is in [packages/desktop-core](../../packages/desktop-core), which both apps use.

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
cargo run --example screenshot -- DIR [PDF] [--notes | --edits | --chat | --library | --start | --update | --memory]   # pictures, no window
cargo install cargo-packager --version 0.11.8 --locked
cargo packager --release --formats app,dmg      # needs the core: tools/build-core/build-core.py
hdiutil convert IN.dmg -format ULMO -o OUT.dmg  # a quarter smaller, as CI does it
```

## Updates

The app reads the `latest.json` of the newest Release, the one the Tauri versions read, and refuses a package whose signature is not of the release key or was
made for another version. So packages must be signed with `tauri signer sign --app-version X.Y.Z`; nothing else of Tauri is used. Nothing is
downloaded or installed before a button is pressed. To try an update with a debug build, serve a list on this machine and set
`TWINLEX_UPDATE_LIST` and `TWINLEX_UPDATE_KEY`.

`cargo packager` must build the app once for each format (`before-each-package-command`): the executable learns at compile time which kind of
package it is in, which decides where its core is and how it is updated.
