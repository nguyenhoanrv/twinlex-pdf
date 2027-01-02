# Development

How to build, test and check the repository. The task graph is `turbo.json`; each package's commands are the `scripts`
of its `package.json`, which wrap `cargo`, `bun` or `node`. CI is `.github/workflows/ci.yml` (every pull request and every push to
`main`; a branch without a pull request is not checked) and `.github/workflows/build.yml` (installers). Where these files and this page disagree, the files win.

## Setup

The repository is an npm workspace (`apps/*`, `packages/*`, one `package-lock.json` at the root) driven by Turborepo.

Needs:

- Node 22.13 or later;
- [Bun](https://bun.com/), the version in `packages/gateway/.bun-version`: it compiles the model gateway;
- the latest Rust through [rustup](https://rustup.rs);
- on macOS, the Xcode Command Line Tools (`xcode-select --install`);
- `python3`, for a few scripts that use only its standard library; the evaluations in `tools/eval` also need [uv](https://docs.astral.sh/uv/);
- on Linux, the packages that the `desktop` job of `.github/workflows/ci.yml` installs;
- on Windows, the Visual Studio Build Tools with C++. Run Cargo from inside the repository: `.cargo/config.toml` there tells the compiler
  where the headers of zlib are, which `freetype-sys` does not find by itself. After an update of `libz-sys` a test of the engine asks for
  the new version in that file. If you set `CFLAGS_x86_64_pc_windows_msvc` yourself, add what that file says.

```bash
npm install      # once, at the root
npm run build --workspace @twinlex/gateway   # the model gateway; again after every change in packages/gateway
```

Every model call of the core goes through that executable (`packages/gateway/dist/twinlex-gateway`), also in the engine's tests, so they
fail without it.

### Turborepo telemetry

Turborepo sends anonymous telemetry unless it is turned off. Either set `export TURBO_TELEMETRY_DISABLED=1` in your
shell (CI sets it), or run `npx turbo telemetry disable` once for the machine. Remote cache is not enabled.

## Turbo commands

```bash
npx turbo run lint typecheck test                            # every package: Biome, tsc, clippy, cargo test
npx turbo run lint test --filter=@twinlex/desktop            # app only: clippy, cargo test
npx turbo run lint test --filter=@twinlex/engine             # the engine: clippy, cargo test (needs the gateway built)
npx turbo run typecheck test --filter=@twinlex/gateway       # the model gateway: builds it, then tests the executable (needs openssl)
```

Test tasks are never cached.

## Engine tests

```bash
npm run build --workspace @twinlex/gateway         # once: some tests call the real gateway
bun tools/build-core/fonts.ts                      # once: the fonts translations are written with
cd packages/engine && cargo test
cargo test --lib                                   # single parts, a few seconds
cargo test --test runs                             # whole translations, about 3 minutes
cargo test --test runs -- rebuild::                # one subject
```

They cost no API: models and downloads are answered by small servers inside the tests. `tests/command.rs` runs the executable itself.
Run the tests of what you change and leave the full set to CI: whole translations side by side overload a laptop.

ONNX Runtime is linked into the executable: the crate `ort` downloads it when it is first compiled. That build needs glibc 2.38, so on an
older Linux compile with `--features onnxruntime-beside` and put Microsoft's `libonnxruntime.so` next to the executable, as `build.ts`
does (`src/onnx.rs`).

`tests/runs/` starts the command as the app does, on synthetic documents, with a stand-in for the model provider (`tests/runs/stub.rs`), so
nothing is paid for. The layout model is downloaded when it is missing. Two translations run at a time.

The documents are in [tools/golden/fixtures](../tools/golden/README.md). `golden.rs` compares every file, event and request of a run with the ones recorded in `tests/runs/golden/`, and every file with its schema.
After an intended change, look at the difference, then record it with `INSTA_UPDATE=always cargo test --test runs -- golden::`
and run `python3 tools/check-no-personal-data.py`, as CI does.

With `TWINLEX_PACKAGE=FOLDER` the same tests run the command of a built core, and `-- --ignored packaged` checks that the folder is complete
and runs on a machine that has nothing else (see [Bundled core](#bundled-core)).

Tests download the models for layout and for reading pictures when they are not there yet (110 MB, once); on a Mac pictures are also read with
Apple Vision. The unit tests that search in a book need the largest model and are ignored by default. CI gets everything first, and so can you:

```bash
cargo run --example get_downloads      # every model and font the engine may download, 290 MB
cargo test --lib -- --ignored          # the search in a book
```

`cargo run --example check_downloads` asks every address of those files whether it still serves them; a workflow does so every week.

## Desktop tests

```bash
cd apps/desktop && cargo test --lib            # the app in a window without a screen, with a core and a gateway made of shell scripts
cd packages/desktop-core && cargo test         # everything of the app that needs no window
cd apps/desktop && cargo run --example screenshot -- DIR [PDF]   # pictures of the screens, to look at after a change
```

Integration with the engine through the fake LLM server, both compiled from `packages/engine` (run `cargo build` there first), is ignored
by default, and runs in the job `engine` of `ci.yml`:

```bash
cd packages/desktop-core
cargo test translate_integration -- --ignored --nocapture --test-threads=1   # translate, rebuild, queue, cancel, export notes; ports 9931-9935 and 9941-9943
cargo test assist_integration -- --ignored --nocapture --test-threads=1      # the assistant; ports 9921-9927
```

One thread is mandatory because one test sets an environment variable; the ports must be free. These tests run the
repository's engine.

`build.yml` opens the packaged app on macOS, Windows and Linux and installs it over version 0.4.10. What needs a hand on a real machine: the
file dialogs, dropping a file on the window, typing Vietnamese with an input method, and an update started with its button.

## Lint and typecheck

CI runs clippy over the engine in the engine job and over the app in the desktop job; warnings fail. The model gateway
typechecks with `tsc`.

[Biome](https://biomejs.dev) lints, formats and sorts the imports of the TypeScript and JavaScript (`packages/gateway`, `packages/contracts`),
configured in the root `biome.jsonc` (line length 140); warnings fail too. To silence one finding, write
`// biome-ignore lint/<group>/<rule>: <reason>` on the line above it. The app is linted with clippy
(`npx turbo run lint --filter=@twinlex/desktop`), and warnings fail there as well.

```bash
npm run lint       # also part of npx turbo run lint; CI runs biome ci in the desktop job
npm run lint:fix   # formats, sorts imports and applies the safe fixes
```

## Code generation

`packages/contracts` owns the JSON Schemas and generates Rust types from them. The generated code is
committed; CI checks it is current.

```bash
npm run gen --workspace @twinlex/contracts             # regenerate (commit the result)
npm run gen --workspace @twinlex/contracts -- --check  # what CI runs: exit 1 with a diff when stale
```

Prerequisites, outputs and schema conventions are in [packages/contracts/README.md](../packages/contracts/README.md).
`gen` is never cached and no task depends on it.

## Desktop app

```bash
cd apps/desktop && cargo run -- [PDF]
```

A debug build keeps its library, settings and model configuration under its own identifier (`com.twinlex.pdf.dev`), apart from the installed
app, so both can be open at the same time. It runs the repository's engine, which `cargo build` in `packages/engine` makes (build it again after a
change there), or a `twinlex` on PATH. It refuses a core too old to have `--progress-json`. Other commands are in
[apps/desktop/README.md](../apps/desktop/README.md#commands).

The icons in `apps/desktop/icons/` are made from `icons/source/icon.png`, which is the AI-generated mark (`logo-b-original.png`) with
transparent corners and a margin. To make them again: `npx tauri icon icons/source/icon.png -o DIR`.

### Installing a local build

```bash
bun tools/build-core/build.ts            # at the root
cd apps/desktop && cargo packager --release --formats app
ditto "installers/Twinlex PDF.app" "/Applications/Twinlex PDF.app"   # macOS, with the app closed
```

Delete `installers/Twinlex PDF.app` afterwards, or Launchpad shows two icons.

The app carries that core in `Contents/Resources/core` (on macOS about 160 MB, 71 MB compressed: the engine with ONNX Runtime, the model gateway and
the fonts; models are downloaded on first use) and uses it before the repository's and an install on PATH, so the repository can be moved or
deleted after installing. To make the app run the repository's code, set the core path in Settings. The core must have `--progress-json` and
the `assist` and `annotate` commands; older ones are skipped.

## Bundled core

```bash
bun tools/build-core/build.ts [FOLDER] [--max-packed-mb N]    # default FOLDER: packages/engine/dist/core (not committed)
TWINLEX_PACKAGE=FOLDER cargo test --manifest-path packages/engine/Cargo.toml --test runs -- --ignored packaged
```

- `build.ts` builds the core for the platform it runs on. Its head says what goes into the folder, and it prints the size of each part. The
  second command checks that nothing is missing and nothing else is there, and runs every command as on a machine without a network that has only
  the app. `TWINLEX_PACKAGE` needs an absolute path.
- Downloads are kept in `packages/engine/.build-cache`.
- On Linux the engine loads `bin/libonnxruntime.so`, which `build.ts` takes from Microsoft's release (version and sha256 are fixed there); on
  macOS and Windows ONNX Runtime is part of `bin/twinlex`. `build.ts` fails when a file needs a glibc newer than 2.35.
- `THIRD-PARTY-NOTICES.md` names the code, models and fonts of others that the engine uses; it is the file of the same name in `packages/engine`.
- The gateway goes to `gateway/`, with `THIRD-PARTY-LICENSES.txt`: Bun's own notice, the full LGPL texts for the libraries Bun links
  (JavaScriptCore, tinycc) and the license of every npm package inside. `packages/gateway/scripts/licenses.ts` writes it and
  fails when a package has no text; the copies in `packages/gateway/THIRD-PARTY-LICENSES/` have to be checked whenever `.bun-version`
  or pi-ai changes.
- Never run `strip` or `patchelf` on the gateway: an executable compiled by Bun no longer starts after it. `linuxdeploy` does that when
  an AppImage is made, so set `PATCHELF` to `tools/build-core/linuxdeploy-patchelf.sh` when you build one outside CI.

## Installers

`.github/workflows/build.yml` makes the `.dmg` on `macos-15`, the NSIS installer on `windows-latest`, and an `AppImage` and a `.deb` on
`ubuntu-22.04` (x86_64) and `ubuntu-22.04-arm` (arm64), with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) configured in
`apps/desktop/Cargo.toml`. It runs on a pull request that touches what goes into the installers, by hand (Run workflow in the Actions tab) and
on a `v*` tag. Linux is built on the oldest system the release supports (glibc 2.35); `build.ts` fails the job if the core needs a
newer one. Each installer is built on its own platform, because the core runs only where it was built.

On each platform the job builds the core, checks it, packages the app, checks the core inside the package again, looks for Python in it, opens
the app, and on Windows and Linux installs it over 0.4.10 as the updater of that version does. The setup program of Windows first deletes the
`core` folder of the version that is there (`preinstall-section` in `apps/desktop/Cargo.toml`), because it otherwise only writes over files. Another job tests and lints the app and the engine on macOS and Windows; Linux is in `ci.yml`.

`.github/workflows/warm-rust-cache.yml` compiles the Rust dependencies of the app and of the engine on `main` when a `Cargo.lock` changes and every three days, because
a tag's run can only read caches made on `main` or by the same tag. `build.yml` finds them only while both files use the same runners, the same
`shared-key` and the same Rust version.

The installers are kept for 7 days as artifacts of the run. On a tag and by hand, the packages that an installed app puts in its own place
(`.app.tar.gz`, `-setup.exe`, `.AppImage`, `.deb`) are signed, and when every platform has succeeded the `Release` job collects them, and
`tools/make-update-list.py` checks each signature against the key in the app and writes `latest.json`, which installed apps read. Only a tag
then makes a draft GitHub Release, so a run by hand is a full rehearsal. When one platform fails, rerun it (`gh run rerun ID --failed`): the
`Release` job follows by itself. Publishing the draft is what makes the version reach users. Linux arm64 is built and kept as an artifact but
is not in the Release (`release: false` in its matrix entry) until it has been checked on a real arm64 system.

`latest.json` is read by every version since 0.1, so the names of its entries must stay. On Linux it has `linux-x86_64-appimage` and
`linux-x86_64-deb` and never the generic `linux-x86_64`, which an install of the other kind would fall back to. An AppImage updates itself when
it runs from a writable file named by `APPIMAGE`. A `.deb` under `/usr` is updated with `dpkg -i`, after the system asks for an administrator
password (`pkexec`). On Windows the app starts the setup program with `SETUP_ARGS` of `update/install.rs` and closes. `dpkg -i` does not fetch new dependencies: a release that adds one needs a manual `apt install` on `.deb` installs, and
its notes must say so.

In the app (`apps/desktop/src/update/`) an update takes two presses: one starts the download, which runs in the background, one
restarts the app to install it; neither ever happens by itself. What must survive the restart (the release notes for "Có gì mới", the open
document) is in `update.json` of the app's data folder. A macOS app opened from the `.dmg` is told to move to Applications before anything is
downloaded.

## Git workflow and releases

`main` is protected by the `protect-main` ruleset: no direct push, no force push, no delete, linear history, and a pull
request with the `ci` checks green is required (squash merge only; the branch is deleted after the merge). The repository
owner may bypass it only when merging a pull request.

- Work on a short branch (`feat/…`, `fix/…`, `docs/…`, `chore/…`), push it, open a pull request. The pull request title is
  the commit message: a conventional-commit prefix and English text (see Conventions). Squash merge.
- Keep a branch to one change and merge it soon; do not keep long-lived branches.
- To release: start `build.yml` by hand on the branch first (a rehearsal, see below), then in a pull request set
  the version in `apps/desktop/Cargo.toml` (and run `cargo check` there, so that `Cargo.lock` follows) and add a `## [X.Y.Z]` section to `CHANGELOG.md`, written for users: 3 to 5 highlights, then the rest under `### Chi tiết`
  (the update dialog shows the highlights and keeps the rest behind "Xem đầy đủ"). After it is merged, tag the merge commit
  `vX.Y.Z` and push the tag. The build refuses a commit that has no green `ci` run (the push of the merge commit to `main`
  provides it; if it is missing, start `ci` by hand on that commit and push the tag again). It checks that the tag, the
  version and the changelog agree, builds the draft Release,
  and takes its notes from the changelog section. The draft exists only when every platform has built and
  every signature is good. Review it, then publish it. After publishing, download the public
  `latest.json` and check it has the macOS, Windows and Linux keys, and update an older install on each platform.
- If a platform has a serious problem after publishing: there is no going back to the old version for people who already
  updated (the updater only offers newer versions and the signature names the version, so an old file cannot be relabelled), so fix it
  by releasing a newer patch version. All three platforms share one version number: macOS and Windows get the same app
  with a new number. To stop only Linux users from receiving a bad update meanwhile, remove the Linux key from the
  `latest.json` of the Release that is "latest": upload the corrected file under a temporary name, then rename it over
  `latest.json` with `PATCH /repos/OWNER/REPO/releases/assets/ID`. Do not use `gh release upload --clobber`: it deletes the file
  first, and for those seconds the update address answers 404 for every platform. Then say in the Release notes that the Linux
  files are known bad. A Linux user who checks for updates after the key is removed sees "this install cannot update itself",
  not a raw error. If Linux is red in CI and you do not want it to hold a release, remove its entry from the build matrix of
  `build.yml` and from `PACKAGES` in `tools/make-update-list.py` in a small pull request.
- To rehearse a release, start `build.yml` by hand on the branch. It signs with the real key and makes no Release.
- The update signing key is in the repository secrets (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`);
  its public half is `KEY` in `apps/desktop/src/update/package.rs`. Losing the key means installed apps can never update again.
- macOS builds are signed with a self-signed certificate (`Twinlex PDF Self-Signed`, repository secrets `MACOS_CERTIFICATE`,
  `MACOS_CERTIFICATE_PASSWORD`; the maintainer keeps a copy in `~/.config/twinlex-signing/`). macOS ties the privacy
  permissions a user has granted to this signature, so keep the same certificate. A new one makes every user grant them again,
  and needs its hash updated in the `Check the macOS app` step of `build.yml`. The app is
  not notarized, so the first install still needs **Open Anyway**. Local builds and forks without the secrets are signed ad-hoc.
- Versions 0.1 to 0.4 were built with Tauri and React, and their core was written in Python; the last commit with that app is at the tag `last-tauri`. For an urgent fix of 0.4.x
  before 0.5 is released: branch from the tag `v0.4.10`, fix it there, set the version (`apps/desktop/package.json` and
  `apps/desktop/src-tauri/Cargo.toml`) and the changelog, start `ci` by hand on that branch, and tag its commit. The tag runs the
  workflows of its own commit, so the old installers are built the old way.
- The repository was renamed from `pdf-translate` to `twinlex-pdf`. GitHub redirects the old address, which installed
  versions still use for updates, so never create another repository named `pdf-translate` under the same account.

## Evaluation

The blind evaluation and the seeded-error test of the review pass are in `tools/eval/` (for example
`uv run --project tools/eval python tools/eval/review-seeded.py`; the folder has an environment of its own). These call a real model and
cost money. Their results are
working notes kept outside git.

## Documentation links

```bash
python3 tools/check-doc-links.py   # every relative link and anchor in README.md, docs/ and the package READMEs
```

## Conventions

- Code comments, docstrings, READMEs and `docs/` are in English.
- In Vietnamese, on purpose: app UI strings (toasts, labels), CLI messages, logs and errors users see, the
  help of `twinlex`, the LLM prompts in the `prompts/` folders of `packages/engine/src` (the hashes of some are locked by
  tests), and the tables in `packages/engine/src/data/`.
- Working notes kept outside git (plans, reports, journals) may be in any language.
- Directives in comments (`// biome-ignore…`, `#[allow]`) keep their
  directive; only the reason is translated.
- Commit messages, pull request titles and descriptions are in English; messages and titles start with a conventional-commit prefix. Older
  commits are in Vietnamese and stay as they are.
- Anything that prints an error or a log line that could carry a key (a provider's 401 text, a request URL) goes through
  `redact` (`packages/engine/src/redact.rs`); the tests that scan output for the key only catch the paths they run, so a new log line needs its own
  check.
