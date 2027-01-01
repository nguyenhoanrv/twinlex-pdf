# Development

How to build, test and check the repository. The task graph is `turbo.json`; each package's commands are the `scripts`
of its `package.json`, which wrap `uv`, `cargo`, `bun` or `node`. CI is `.github/workflows/ci.yml` (every pull request and every push to
`main`; a branch without a pull request is not checked) and `.github/workflows/build.yml` (installers). Where these files and this page disagree, the files win.

## Setup

The repository is an npm workspace (`apps/*`, `packages/*`, one `package-lock.json` at the root) driven by Turborepo,
plus a uv virtual workspace (root `pyproject.toml`, member `packages/core`, one `uv.lock` and `.venv` at the root).

Needs:

- [uv](https://docs.astral.sh/uv/) (Python 3.12 or 3.13 comes from it);
- Node 22.13 or later;
- [Bun](https://bun.com/), the version in `packages/gateway/.bun-version`: it compiles the model gateway;
- the latest Rust through [rustup](https://rustup.rs);
- on macOS, the Xcode Command Line Tools (`xcode-select --install`);
- on Linux, the packages that the `desktop` job of `.github/workflows/ci.yml` installs;
- on Windows, the Visual Studio Build Tools with C++. Run Cargo from inside the repository: `.cargo/config.toml` there tells the compiler
  where the headers of zlib are, which `freetype-sys` does not find by itself. After an update of `libz-sys` a test of the engine asks for
  the new version in that file. If you set `CFLAGS_x86_64_pc_windows_msvc` yourself, add what that file says.

```bash
npm install      # once, at the root
uv sync          # the core's Python environment (CI uses uv sync --frozen)
npm run build --workspace @twinlex/gateway   # the model gateway; again after every change in packages/gateway
```

Every model call of the core goes through that executable (`packages/gateway/dist/twinlex-gateway`), also in the core's tests, so they
fail without it.

### Turborepo telemetry

Turborepo sends anonymous telemetry unless it is turned off. Either set `export TURBO_TELEMETRY_DISABLED=1` in your
shell (CI sets it), or run `npx turbo telemetry disable` once for the machine. Remote cache is not enabled.

## Turbo commands

```bash
npx turbo run lint typecheck test                            # every package: Biome, tsc, ruff, pyright, clippy, cargo test, the core's quick tests
npx turbo run lint typecheck --filter=@twinlex/core          # core only: ruff check, ruff format --check, pyright
npx turbo run lint test --filter=@twinlex/desktop            # app only: clippy, cargo test
npx turbo run lint test --filter=@twinlex/engine             # the Rust engine: clippy, cargo test (needs the gateway built)
npx turbo run test --filter=@twinlex/core                    # the core's quick tests only
npx turbo run typecheck test --filter=@twinlex/gateway       # the model gateway: builds it, then tests the executable (needs openssl)
```

Test tasks are never cached.

## Python tests

pytest, configured in the root `pyproject.toml` (test paths `packages/core/tests` and `tools/build-core/checks`). The
tests cost no API: they start the fake LLM server (`packages/core/tests/support/stub_llm.py`) on a free port when
needed. Pipeline tests run on synthetic PDFs from `tools/golden/fixtures/`; cases that need `samples/` or macOS skip
themselves with a reason.

### Three tiers

| When | What | Where |
|---|---|---|
| While changing code | Quick tests: no translation pipeline, one process, under a minute | Your machine |
| Every push to `main` and every pull request | Every scenario on synthetic documents, plus the Linux golden | CI |
| Before a release | What CI cannot run: the variants on real documents (`samples`), Apple Vision, the macOS golden. One after another, so expect tens of minutes | The owner's Mac |

```bash
npm test --workspace @twinlex/core                   # quick tests
npm run test:release --workspace @twinlex/core       # before a release
uv run pytest -q "packages/core/tests/test_rebuild.py::test_rebuild_by_page[synthetic]"   # the scenario of the code you changed
```

A pipeline scenario starts the whole translation several times and uses several cores, so run the one you need and leave the
full set to CI: running them side by side overloads a laptop. `uv run pytest -q -m "not samples and not macos"` runs
the pytest part of CI in one process.

Markers (root `pyproject.toml`):

- `slow`: starts the full BabelDOC pipeline. The quick tests are the ones without any of these three markers, so a new
  test that translates a document needs this one.
- `samples`: needs the real documents in `samples/`, which is gitignored and exists only on the owner's machine.
- `macos`: needs Apple Vision.

`samples/` holds, for example, `samples/bert/bert.pdf` (two scenarios also run on it: `@on_the_real_book_too`) and `samples/scan/`.

A test that only looks at a message or an exit code should call the function behind the command (`check_connection`,
`catalog.build`) and leave one case to the real command: every start of the CLI is a new Python process.

### Shards

CI runs one job per shard. The shards are declared in `packages/core/tests/shards.toml`, and the job list is read from
`run-test-shards.py --list`. The last shard, `rest`, is every test not listed, so a new test always runs somewhere; before
it runs, the script checks with `--collect-only` that each test is in exactly one shard. Shards are balanced on measured
durations. The `protect-main` ruleset requires the jobs by name, so a change to the shard names needs the ruleset changed too.

```bash
uv run python tools/run-test-shards.py --shard rebuild -- --durations=20   # one shard, as its CI job runs it
```

The jobs skip their steps when no file the core's tests read has changed since the last commit of `main` with a green CI
run, for example after a change to the app or to the docs. The files that do not count are the `unrelated` list in
`shards.toml`; everything else does.

On macOS, the CLI processes the tests spawn run the layout model with onnxruntime's CPU provider, like Linux (about 7
seconds faster per call); `TWINLEX_TEST_COREML=1` keeps CoreML. The switch is in
`packages/core/tests/support/pytest_plugin.py` and `support/cpu-provider/`.

### Where the tests are

| Test file | Covers |
|---|---|
| `test_parmap.py` | Paragraph map, translation memory, proxy lookups |
| `test_rebuild.py` | Rebuild, paragraph edits, glossary edits, cancel and failure midway |
| `test_redact.py` | Key redaction (also of every variable the catalog marks as secret), configuration only from `--env-file`, the format of the app's managed key file |
| `test_runs_ledger.py` | Run ledger, cost in events, review log per run, resume after cancel |
| `test_append.py` | Appending pages |
| `test_check_command.py` | The `check` command |
| `test_catalog.py`, `test_catalog_live.py` | The `catalog` command: provider table, models from the gateway's bundled list and live lists (fake servers) |
| `test_gateway.py` | Starting, sharing and ending the model gateway; which variables it gets |
| `test_stop_rules.py`, `test_stop_and_continue.py` | Stopping when the quota, the money or the key is refused; going on with another model |
| `test_secrets_stay_inside.py` | A run with an account: its token and the keys are in no command line, event, log or output file |
| `test_saved_configuration.py` | Configurations saved by the versions before the model gateway |
| `test_custom_endpoint_key.py` | Which key a self-chosen endpoint receives |
| `test_assist.py`, `test_book_index.py`, `test_embed_model.py` | The Python core's reading assistant and search in a book; the app uses those of the engine |
| `test_annotate.py` | Annotation export |
| `test_toc_page.py` | Contents pages; set `TOC_CHECK_PDF=<pdf>` to print the contents pages detected in a real PDF |
| `test_figure_labels.py` | Text inside image figures |
| `test_review_log_title.py` | Review log, unfinished part, document title, layout labels |
| `test_japanese_text.py` | Japanese sources: prompt, glossary, guard, proxy |
| `test_glossary_trim.py` | Page selection and reference trimming of pass 0 |
| `test_babeldoc_fonts.py` | The trimmed BabelDOC font table |
| `test_after_import.py`, `test_babeldoc_layout.py`, `test_babeldoc_tap.py` | The other changes to BabelDOC: import hook, layout model, data of the paragraph map |
| `test_drawn_text.py` | Finding translated paragraphs in the finished PDF |
| `test_imagepage_*.py` | Image-only pages: OCR, layout, translation, redraw |
| `test_downloads.py`, `test_first_run.py`, `test_bundled_assets.py` | Files downloaded on first use: broken, cut and cancelled downloads, fallback address, no network, links left by old versions |
| `test_ocr_rapid.py`, `test_deskew_box.py` | OCR of scanned pages with RapidOCR, straightening |
| `tools/build-core/checks/test_ssim_shim.py` | The reduced `structural_similarity` of the bundled core |

Files without a directory are in `packages/core/tests/`.

## Golden

`tools/golden/golden.py` answers one question: does the pipeline still write exactly what it wrote at tag
`pre-restructure`? It drives the core against the fake LLM server, so it costs nothing. Commands, layout and how the
Linux baseline was recorded with Docker are in [tools/golden/README.md](../tools/golden/README.md).

```bash
uv run python tools/golden/golden.py compare   # exit 0 = same as tools/golden/baseline-<platform>
uv run python tools/golden/golden.py compare --engine rust   # the same through the Rust engine, built first
uv run python tools/golden/golden.py record    # overwrite the baseline (only for an intended change)
```

- `baseline-darwin` holds all five fixtures and is checked on the owner's Mac by `test:release`; `baseline-linux` holds `text`, `toc` and
  `ja` (no image pages, which Linux reads with RapidOCR) and is checked in CI as a shard.
- Golden on darwin always runs CoreML (it builds its own environment for the child process, without the CPU-provider
  switch of the tests).
- Run it on its own, not next to other tests: it starts the translation pipeline many times.
- Before committing a baseline, run `uv run python tools/check-no-personal-data.py` (CI runs it in the golden job).

## Engine tests

```bash
npm run build --workspace @twinlex/gateway         # once: some tests call the real gateway
bun tools/build-core/fonts.ts                      # once: the fonts translations are written with
cd packages/engine && cargo test
cargo test --lib                                   # single parts, a few seconds
cargo test --test runs                             # whole translations, about 3 minutes
cargo test --test runs -- rebuild::                # one subject
```

They cost no API: models and downloads are answered by small servers inside the tests. `tests/command.rs` runs the executable itself,
also for a command handed to the Python core (played by a script). One test needs the real embedding model in `~/.cache/twinlex/embed`:
`cargo test the_real_model -- --ignored`. `uv run python tools/eval/book-retrieval.py --engine rust` scores the search in a book on a
question set, `--engine python` the Python core's, both without a model call.

ONNX Runtime is linked into the executable: the crate `ort` downloads it when it is first compiled. That build needs glibc 2.38, so on an
older Linux compile with `--features onnxruntime-beside` and put Microsoft's `libonnxruntime.so` next to the executable, as `build-core.py`
does (`src/onnx.rs`).

`tests/runs/` starts the command as the app does, on synthetic documents, with a stand-in for the model provider (`tests/runs/stub.rs`), so
nothing is paid for. The layout model is downloaded when it is missing. Two translations run at a time.

`golden.rs` compares every file, event and request of a run with the ones recorded in `tests/runs/golden/`, and every file with its schema.
After an intended change, look at the difference, then record it with `INSTA_UPDATE=always cargo test --test runs -- golden::`.

With `TWINLEX_PACKAGE=FOLDER` the same tests run the command of a built core, and `-- --ignored packaged` checks that the folder is complete
and runs on a machine that has nothing else. `bun tools/build-core/build.ts` builds such a core without Python; the app does not use it yet.

The Python core's tests of whole translations can start the engine instead of the Python core too; those for images, scans and Japanese have
no successor in `tests/runs/` yet:

```bash
TWINLEX_TEST_ENGINE=rust uv run pytest packages/core/tests/test_progress_json.py packages/core/tests/test_stop_and_continue.py \
  packages/core/tests/test_parmap.py packages/core/tests/test_rebuild.py packages/core/tests/test_append.py packages/core/tests/test_retranslate.py
```

Only the tests that start the command `twinlex` change.

Reading pictures is tested with the real engines by hand, because CI has neither the models nor Apple Vision. The first translation of a scan
downloads the models; a Mac tests both engines: `cargo test --lib reading:: -- --ignored`.

## Desktop tests

```bash
cd apps/desktop && cargo test --lib            # the app in a window without a screen, with a core and a gateway made of shell scripts
cd packages/desktop-core && cargo test         # everything of the app that needs no window
cd apps/desktop && cargo run --example screenshot -- DIR [PDF]   # pictures of the screens, to look at after a change
```

Integration with the engine through the fake LLM server, both compiled from `packages/engine` (run `cargo build` there first), is ignored
by default:

```bash
cd packages/desktop-core
cargo test translate_integration -- --ignored --nocapture --test-threads=1   # translate, rebuild, queue, cancel, export notes; ports 9931-9935 and 9941-9943
cargo test assist_integration -- --ignored --nocapture --test-threads=1      # the assistant; ports 9921-9927
```

One thread is mandatory because one test sets an environment variable; the ports must be free. These tests run the
repository's core: the engine when it has been built, else `uv run`.

`build.yml` opens the packaged app on macOS, Windows and Linux and installs it over version 0.4.10. What needs a hand on a real machine: the
file dialogs, dropping a file on the window, typing Vietnamese with an input method, and an update started with its button.

## Lint and typecheck

Ruff and pyright of the core are pinned in the uv `dev` group and configured in `packages/core/pyproject.toml` (rules E,
F, W, I, PLR0913, PLR0915, line length 140; pyright basic for `src/`, `tests/` only fails on unresolved imports; the
generated `twinlex/contracts/` is excluded). Fix formatting with:

```bash
cd packages/core && uv run ruff format . && uv run ruff check --fix .
```

CI runs the core's lint and typecheck once, in the desktop job, which already has uv and node. The model gateway
typechecks with `tsc`.

[Biome](https://biomejs.dev) lints, formats and sorts the imports of the TypeScript and JavaScript (`packages/gateway`, `packages/contracts`),
configured in the root `biome.jsonc` (line length 140, like ruff); warnings fail too. To silence one finding, write
`// biome-ignore lint/<group>/<rule>: <reason>` on the line above it. The app is linted with clippy
(`npx turbo run lint --filter=@twinlex/desktop`), and warnings fail there as well.

```bash
npm run lint       # also part of npx turbo run lint; CI runs biome ci in the desktop job
npm run lint:fix   # formats, sorts imports and applies the safe fixes
```

## Code generation

`packages/contracts` owns the JSON Schemas and generates Python and Rust types from them. The generated code is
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
app, so both can be open at the same time. It runs the repository's core: the engine when `cargo build` has been run in `packages/engine` (build it again after a
change there), else `uv run --package twinlex twinlex`; or a core installed with
`uv tool install --from /path/to/twinlex/packages/core twinlex`. It refuses a core too old to have `--progress-json`. Other commands are in
[apps/desktop/README.md](../apps/desktop/README.md#commands).

The icons in `apps/desktop/icons/` are made from `icons/source/icon.png`, which is the AI-generated mark (`logo-b-original.png`) with
transparent corners and a margin. To make them again: `npx tauri icon icons/source/icon.png -o DIR`.

### Installing a local build

```bash
uv run python tools/build-core/build-core.py            # at the root
cd apps/desktop && cargo packager --release --formats app
ditto "installers/Twinlex PDF.app" "/Applications/Twinlex PDF.app"   # macOS, with the app closed
```

Delete `installers/Twinlex PDF.app` afterwards, or Launchpad shows two icons.

The app carries that core in `Contents/Resources/core` (about 495 MB, about 195 MB compressed: the engine with ONNX Runtime, portable Python,
libraries, the model gateway and BabelDOC fonts; models are downloaded on first use) and uses it before the repository's `uv run twinlex` and an
install on PATH, so the repository can be moved or deleted after installing. To make the app run the repository's code,
set the core path in Settings. The core must have `--progress-json` and the `assist` and `annotate` commands; older
ones are skipped.

## Bundled core

```bash
uv run python tools/build-core/build-core.py [OUT_DIR]               # default OUT_DIR: packages/core/dist/core (not committed)
uv run python tools/build-core/checks/bundled-core-check.py --trace  # every command of the bundled core in a clean, offline environment
```

- `build-core.py` builds the core for Apple-silicon macOS, Windows x64 or Linux from the engine (`bin/twinlex`, compiled here, so it needs Rust), uv's portable Python, the libraries in
  `uv.lock`, the model gateway (compiled here, so it needs Bun and `npm install`), the BabelDOC fonts, and the launcher `launch.py` copied from
  `tools/build-core/core-launch.py`. It needs the network while building and prints the size of each part. Its only
  argument is the output directory, so do not pass `--help`. A core runs only on the platform that built it.
- The bundled core carries no Python bytecode: the first translation is about 3 seconds slower while it compiles into
  `~/Library/Caches/twinlex/pycache` (Windows: `%LOCALAPPDATA%\twinlex\pycache`; about 60 MB); later runs
  are normal.
- The layout, OCR and embedding models are downloaded into `packages/core/.build-cache/home` for the check only, not put into the core.
  `bundled-core-check.py` first runs without them and without network, on a user folder as version 0.4.10 left it.
- On Linux the engine loads `bin/libonnxruntime.so`, which `build-core.py` takes from Microsoft's release (version and sha256 are fixed
  there); on macOS and Windows ONNX Runtime is part of `bin/twinlex`.
- libpython and the libonnxruntime of the Python package are removed only when no binary links to them: some builds of uv's portable Python need libpython,
  others do not.
- The check fails when two files over 1 MB are identical, when a symlink leads nowhere
  and, on macOS, when any symlink is left (an installer holds a copy of its target). `--max-packed-mb`
  fails it when the core grows past a limit.
- The fonts are trimmed (see [architecture.md](architecture.md#pipeline)).
- The gateway goes to `gateway/`, with `THIRD-PARTY-LICENSES.txt`: Bun's own notice, the full LGPL texts for the libraries Bun links
  (JavaScriptCore, tinycc) and the license of every npm package inside. `packages/gateway/scripts/licenses.ts` writes it and
  fails when a package has no text; the copies in `packages/gateway/THIRD-PARTY-LICENSES/` have to be checked whenever `.bun-version`
  or pi-ai changes.
- Never run `strip` or `patchelf` on the gateway: an executable compiled by Bun no longer starts after it. `linuxdeploy` does that when
  an AppImage is made, so set `PATCHELF` to `tools/build-core/linuxdeploy-patchelf.sh` when you build one outside CI.
- After every upgrade of pdf2zh_next or BabelDOC, run `bundled-core-check.py --trace`: it runs every
  command of the bundled core in a clean environment with the network blocked, and lists the packages no path loads, so
  the trim list in `build-core.py` does not cut something needed.

## Installers

`.github/workflows/build.yml` makes the `.dmg` on `macos-15`, the NSIS installer on `windows-latest`, and an `AppImage` and a `.deb` on
`ubuntu-22.04` (x86_64) and `ubuntu-22.04-arm` (arm64), with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) configured in
`apps/desktop/Cargo.toml`. It runs on a pull request that touches what goes into the installers, by hand (Run workflow in the Actions tab) and
on a `v*` tag. Linux is built on the oldest system the release supports (glibc 2.35); `glibc-baseline.py` fails the job if the core needs a
newer one. Each installer is built on its own platform, because the core runs only where it was built.

On each platform the job builds the core, runs `bundled-core-check.py --trace`, packages the app, opens it, and on Windows and Linux installs
it over 0.4.10 as the updater of that version does. Another job tests and lints the app and the engine on macOS and Windows; Linux is in `ci.yml`.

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
  the commit message: a conventional-commit prefix and Vietnamese text (see Conventions). Squash merge.
- Keep a branch to one change and merge it soon; do not keep long-lived branches.
- To release: run `npm run test:release --workspace @twinlex/core` on the Mac (see Three tiers), then in a pull request set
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
- Versions 0.1 to 0.4 were built with Tauri and React; the last commit with that app is at the tag `last-tauri`. For an urgent fix of 0.4.x
  before 0.5 is released: branch from the tag `v0.4.10`, fix it there, set the version (`apps/desktop/package.json` and
  `apps/desktop/src-tauri/Cargo.toml`) and the changelog, start `ci` by hand on that branch, and tag its commit. The tag runs the
  workflows of its own commit, so the old installers are built the old way.
- The repository was renamed from `pdf-translate` to `twinlex-pdf`. GitHub redirects the old address, which installed
  versions still use for updates, so never create another repository named `pdf-translate` under the same account.

## Evaluation

The blind evaluation and the seeded-error test of the review pass are in `tools/eval/` (for example
`uv run python tools/eval/review-seeded.py`). These call a real model and cost money. Their results are
working notes kept outside git.

## Documentation links

```bash
python3 tools/check-doc-links.py   # every relative link and anchor in README.md, docs/ and the package READMEs
```

## Conventions

- Code comments, docstrings, READMEs and `docs/` are in English.
- In Vietnamese, on purpose: app UI strings (toasts, labels), CLI messages, logs and errors users see, the
  argparse help and the docstring of `packages/core/src/twinlex/cli.py` (it is the head of
  `twinlex --help`), LLM prompts in `packages/core/src/twinlex/prompts/` (their hashes are locked by a
  test), and the data tables `data/*.csv`.
- Working notes kept outside git (plans, reports, journals) may be in any language.
- Directives in comments (`# noqa`, `# type: ignore`, `// biome-ignore…`, `#[allow]`) keep their
  directive; only the reason is translated.
- Commit messages use conventional-commit prefixes; their text is in Vietnamese.
- Anything that prints an error or a log line that could carry a key (a provider's 401 text, a request URL) goes through
  `config.redact()`; the tests that scan output for the key only catch the paths they run, so a new log line needs its own
  check.
