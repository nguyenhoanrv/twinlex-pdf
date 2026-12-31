# Development

How to build, test and check the repository. The task graph is `turbo.json`; each package's commands are the `scripts`
of its `package.json`, which wrap `uv`, `vitest`, `cargo` or `node`. CI is `.github/workflows/ci.yml` (every pull request and every push to
`main`; a branch without a pull request is not checked) and `.github/workflows/build.yml` (installers). Where these files and this page disagree, the files win.

## Setup

The repository is an npm workspace (`apps/*`, `packages/*`, one `package-lock.json` at the root) driven by Turborepo,
plus a uv virtual workspace (root `pyproject.toml`, member `packages/core`, one `uv.lock` and `.venv` at the root).

Needs:

- [uv](https://docs.astral.sh/uv/) (Python 3.12 or 3.13 comes from it);
- Node 22.13 or later (PDF.js 6 requires it; the tests of `packages/contracts` need 22.18 or later for type stripping);
- [Bun](https://bun.com/), the version in `packages/gateway/.bun-version`: it compiles the model gateway;
- the latest Rust through [rustup](https://rustup.rs);
- on macOS, the Xcode Command Line Tools (`xcode-select --install`).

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
npx turbo run lint typecheck test                            # every package: Biome, tsc, ruff, pyright, vitest, cargo test, the core's quick tests
npx turbo run lint typecheck --filter=@twinlex/core          # core only: ruff check, ruff format --check, pyright
npx turbo run typecheck test --filter=@twinlex/desktop       # app only (builds the UI before cargo test)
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
| `test_assist.py` | The reading assistant |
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
uv run python tools/golden/golden.py record    # overwrite the baseline (only for an intended change)
```

- `baseline-darwin` holds all five fixtures and is checked on the owner's Mac by `test:release`; `baseline-linux` holds `text`, `toc` and
  `ja` (no image pages, which Linux reads with RapidOCR) and is checked in CI as a shard.
- Golden on darwin always runs CoreML (it builds its own environment for the child process, without the CPU-provider
  switch of the tests).
- Run it on its own, not next to other tests: it starts the translation pipeline many times.
- Before committing a baseline, run `uv run python tools/check-no-personal-data.py` (CI runs it in the golden job).

## Desktop tests

```bash
cd apps/desktop && npm test       # vitest for the UI logic, then cargo test for the Rust side
```

`cargo test` needs the UI built first (`npm run build`), or use `npx turbo run test --filter=@twinlex/desktop`
at the root, which builds it.

Integration with the real core through the fake LLM server is ignored by default:

```bash
cd apps/desktop/src-tauri
cargo test translate_integration -- --ignored --nocapture --test-threads=1   # translate, rebuild, queue, cancel, export notes; ports 9931-9935 and 9941-9943
cargo test assist_integration -- --ignored --nocapture --test-threads=1      # the assistant; ports 9921-9927
```

One thread is mandatory because one test sets an environment variable; the ports must be free. These tests run the
repository's core through `uv run`.

### Linux GUI checks

`tools/gui-e2e/` drives the packaged Linux AppImage (the release file, with its real core and the fake LLM server) through
`tauri-driver` and WebdriverIO under Xvfb. It is not an npm workspace on purpose, so the desktop job's `npm ci` never installs
WebdriverIO. CI does not run it: run it by hand on an Ubuntu machine against the AppImage of a build (the `twinlex-appimage`
artifact of the `Linux x64` job).

On an Ubuntu machine (a VM works) with `xvfb webkit2gtk-driver imagemagick dbus-x11 python3-xlib` and `cargo install tauri-driver --locked`:

```bash
cd tools/gui-e2e && npm ci
TWINLEX_APPIMAGE_FILE=/path/to/Twinlex.AppImage \
TWINLEX_E2E_SAMPLES=/path/to/samples \            # make-ci-samples.py output (text.pdf ...)
TWINLEX_E2E_STUB="env PYTHONPATH=<core>/site-packages <core>/python/bin/python3 -s packages/core/tests/support/stub_llm.py" \
E2E_OUT=./out \                                    # a screenshot of the display at the end of every test
xvfb-run -a --server-args="-screen 0 1600x1000x24" dbus-run-session -- npx wdio run wdio.conf.mjs
```

Each spec file gets its own `HOME` and XDG directories. The native file dialog and a real drag-and-drop cannot be driven by
WebDriver: a drop is simulated by emitting Tauri's `tauri://drag-drop` event, and those two paths are checked by hand on a real machine.

### Linux updater checks

`tools/gui-e2e/updater/` checks that the AppImage updates itself, on two test builds and a fake update server (`serve.py`); the
release key, the release endpoint and the release `tauri.conf.json` are never involved (a Rust test of `updates.rs` keeps
the test overrides out of that file). Like the GUI checks it is run by hand on an Ubuntu machine, not by CI.

```bash
# 1. With the Linux core in apps/desktop/src-tauri/resources/core and the UI built: two signed builds, 0.0.1-t1 (AppImage + .deb)
#    and 0.0.2-t2, with a test key generated on the spot, plain-HTTP endpoint 127.0.0.1:8765 and pubkey set through --config.
tools/gui-e2e/updater/make-test-builds.sh /var/tmp/updater-builds
# 2. Install the t1 .deb (the last check opens /usr/bin/app), then run the checks like the GUI ones, with the config of the updater:
cd tools/gui-e2e && TWINLEX_UPDATER_BUILDS=/var/tmp/updater-builds ... npx wdio run wdio.updater.conf.mjs
```

One spec file per scenario: the update itself (new version found, downloaded, file replaced, restart as t2, data kept), a signature
that belongs to another file, a key the app does not trust, a download cut halfway, a folder that cannot be written, an older
version offered, the unpacked `squashfs-root/AppRun` tree (it may not update itself nor overwrite its executable) and the `.deb`
install (it is offered the update; typing the administrator password is checked by hand). A refused update must leave the installed file byte for byte unchanged. Not covered here: an update while a
translation runs (unit tests of `use-app-update`) and a manifest with one broken platform entry.

## Lint and typecheck

Ruff and pyright of the core are pinned in the uv `dev` group and configured in `packages/core/pyproject.toml` (rules E,
F, W, I, PLR0913, PLR0915, line length 140; pyright basic for `src/`, `tests/` only fails on unresolved imports; the
generated `twinlex/contracts/` is excluded). Fix formatting with:

```bash
cd packages/core && uv run ruff format . && uv run ruff check --fix .
```

CI runs the core's lint and typecheck once, in the desktop job, which already has uv and node. The TypeScript packages
typecheck with `tsc` (`npm run typecheck`).

[Biome](https://biomejs.dev) lints, formats and sorts the imports of TypeScript, JavaScript and CSS (`apps/desktop`, `packages/contracts`, `tools/gui-e2e`), configured in the root
`biome.jsonc` (line length 140, like ruff); warnings fail too. Generated types and the shadcn components in `components/ui` are
left out. To silence one finding, write `// biome-ignore lint/<group>/<rule>: <reason>` on the line above it.

```bash
npm run lint       # also part of npx turbo run lint; CI runs biome ci in the desktop job
npm run lint:fix   # formats, sorts imports and applies the safe fixes
```

## Code generation

`packages/contracts` owns the JSON Schemas and generates Python, Rust and TS types from them. The generated code is
committed; CI checks it is current.

```bash
npm run gen --workspace @twinlex/contracts             # regenerate (commit the result)
npm run gen --workspace @twinlex/contracts -- --check  # what CI runs: exit 1 with a diff when stale
```

Prerequisites, outputs and schema conventions are in [packages/contracts/README.md](../packages/contracts/README.md).
`gen` is never cached and no task depends on it.

## Desktop app

Run from source:

```bash
npm install && cd apps/desktop && npm run tauri:dev   # install at the repository root (npm workspaces)
```

`tauri:dev` merges `src-tauri/tauri.dev.conf.json`: the dev app is "Twinlex PDF Dev" with its own identifier
(`com.twinlex.pdf.dev`) and an orange DEV icon (`src-tauri/icons-dev/`). Tauri keeps the app's data under the
identifier, so the library, settings and model config of a dev run are separate from the installed release, and a dev run
never checks for updates. Both can be open at the same time. The icons are generated from `src-tauri/icon-src/icon.png` and `icon-dev.png` with
`npm run tauri icon <png> [-- -o <dir>]`; delete the generated `android/`, `ios/` and `64x64.png`. `icon.png` is the
AI-generated mark (`logo-b-original.png`) with transparent corners and a margin; `icon-dev.png` adds the orange DEV band.

From source, the app runs the repository's core with `uv run --package twinlex twinlex`, or a core
installed with `uv tool install --from /path/to/twinlex/packages/core twinlex`. It refuses a core too old to
have `--progress-json`. Other app commands (shadcn components, the override-guard cases, Rust tests) are in
[apps/desktop/README.md](../apps/desktop/README.md#commands).

### Installing a local build

```bash
apps/desktop/scripts/install-local.sh              # build the core, build the release, install to /Applications/Twinlex PDF.app
apps/desktop/scripts/install-local.sh --no-build   # only copy the bundle already built
```

`install-local.sh` builds the self-contained core (`tools/build-core/build-core.py`), builds with `npm run tauri
build`, deletes the old version in /Applications, then copies the new one. After installing, the `.app` in the build
directory is deleted so Launchpad does not show several icons; to reinstall, build again.

The app carries that core in `Contents/Resources/core` (about 460 MB, about 180 MB compressed: portable Python,
libraries, the model gateway and BabelDOC fonts; models are downloaded on first use) and uses it before the repository's `uv run twinlex` and an
install on PATH, so the repository can be moved or deleted after installing. To make the app run the repository's code,
set the core path in Settings. The core must have `--progress-json` and the `assist` and `annotate` commands; older
ones are skipped.

## Bundled core

```bash
uv run python tools/build-core/build-core.py [OUT_DIR]               # default OUT_DIR: apps/desktop/src-tauri/resources/core (not committed)
uv run python tools/build-core/checks/bundled-core-check.py --trace  # every command of the bundled core in a clean, offline environment
```

- `build-core.py` builds the core for Apple-silicon macOS or Windows x64 from uv's portable Python, the libraries in
  `uv.lock`, the model gateway (compiled here, so it needs Bun and `npm install`), the BabelDOC fonts, and the launcher `launch.py` copied from
  `tools/build-core/core-launch.py`. It needs the network while building and prints the size of each part. Its only
  argument is the output directory, so do not pass `--help`. A core runs only on the platform that built it.
- The bundled core carries no Python bytecode: the first translation is about 3 seconds slower while it compiles into
  `~/Library/Caches/twinlex/pycache` (Windows: `%LOCALAPPDATA%\twinlex\pycache`; about 60 MB); later runs
  are normal.
- The layout and OCR models are downloaded into `apps/desktop/.build-cache/home` for the check only, not put into the core.
  `bundled-core-check.py` first runs without them and without network, on a user folder as version 0.4.10 left it.
- libpython and libonnxruntime are removed only when no binary links to them: some builds of uv's portable Python need libpython,
  others do not.
- The check fails when two files over 1 MB are identical, when a symlink leads nowhere (Tauri stops there)
  and, on macOS, when any symlink is left (Tauri copies its target). `--max-packed-mb`
  fails it when the core grows past a limit.
- The fonts are trimmed (see [architecture.md](architecture.md#pipeline)).
- The gateway goes to `gateway/`, with `THIRD-PARTY-LICENSES.txt`: Bun's own notice, the full LGPL texts for the libraries Bun links
  (JavaScriptCore, tinycc) and the license of every npm package inside. `packages/gateway/scripts/licenses.ts` writes it and
  fails when a package has no text; the copies in `packages/gateway/THIRD-PARTY-LICENSES/` have to be checked whenever `.bun-version`
  or pi-ai changes.
- Never run `strip` or `patchelf` on the gateway: an executable compiled by Bun no longer starts after it. `linuxdeploy` does that when
  Tauri packages an AppImage, so set `PATCHELF` to `tools/build-core/linuxdeploy-patchelf.sh` when you build one outside CI.
- After every upgrade of pdf2zh_next or BabelDOC, run `bundled-core-check.py --trace`: it runs every
  command of the bundled core in a clean environment with the network blocked, and lists the packages no path loads, so
  the trim list in `build-core.py` does not cut something needed.

## Installers

`.github/workflows/build.yml` builds the `.dmg` on `macos-15`, the NSIS installer on `windows-latest`, and on Linux an
`AppImage` and a `.deb` on `ubuntu-22.04` (x86_64) and `ubuntu-22.04-arm` (arm64), when a `v*` tag is pushed or Run
workflow is clicked in the Actions tab. Linux is built on the oldest system the release supports (glibc 2.35, WebKitGTK
4.1), because a Tauri app only runs on systems at least that new; `glibc-baseline.py` fails the job if the core needs a
newer glibc. On each platform it builds the core with `tools/build-core/build-core.py`, runs `bundled-core-check.py --trace`,
installs only the packages of the app and the gateway (`npm ci --workspace @twinlex/desktop --workspace @twinlex/gateway`, without turbo),
runs `npm run build` and
`npm test` (vitest and `cargo test`). Each installer must be built on its own platform, because the core runs only where it
was built. `fail-fast` is off: a red Linux job does not stop the macOS and Windows builds.

`.github/workflows/warm-rust-cache.yml` compiles the app's Rust dependencies on `main` when `Cargo.lock` changes and every three days, because
a tag's run can only read caches made on `main` or by the same tag. `build.yml` finds them only while both files use the same runners, the same
`shared-key` and the same Rust version.

A manual run then packages the installer as an artifact (kept 7 days). A tag run uses `tauri-action` to create a draft
GitHub Release with the installers, the signed update packages (`.app.tar.gz`, the Linux `.AppImage` and `.deb`, each with its `.sig`)
and `latest.json`, which the app's updater reads. Publishing the draft is what makes the version reach users. Linux arm64
is built and uploaded as an artifact but is not in the Release yet (`release: "no"` in its matrix entry) until it has been
checked on a real arm64 system.

On Linux the app asks `update_support`: an AppImage updates itself when it runs from a writable AppImage file named by
`APPIMAGE`; a `.deb` installed under `/usr` updates itself with `dpkg -i`, after the system asks for an administrator
password (`pkexec`, else a `zenity`/`kdialog` box, else `sudo` in the terminal the app was started from). `dpkg -i` does not
fetch new dependencies: a release that adds one needs a manual `apt install` on `.deb` installs, and its notes must say so.
So `latest.json` holds `linux-x86_64-appimage` and `linux-x86_64-deb` (plus the `aarch64` pair once arm64 is released) and
never the generic `linux-x86_64`. After all platform jobs, the `Release check` job (`tools/release-check.py`, tests in
`tools/test_release_check.py`) fails
if a platform's build failed or a file or key is missing, removes other Linux keys, and rebuilds a lost Linux key
from its `.sig`. It also writes each file's `size` into `latest.json`, which the app shows before a download.

In the app (`apps/desktop/src/update/`) an update takes two presses: one starts the download, which runs in the background, one
restarts the app to install it; neither ever happens by itself. The app checks 5 seconds after it opens and every 6 hours. What must survive
the restart (the release notes for "Có gì mới", the open document) is in `update.json` of the app's data folder. A macOS app opened from the
`.dmg` is told to move to Applications before anything is downloaded.

## Git workflow and releases

`main` is protected by the `protect-main` ruleset: no direct push, no force push, no delete, linear history, and a pull
request with the `ci` checks green is required (squash merge only; the branch is deleted after the merge). The repository
owner may bypass it only when merging a pull request.

- Work on a short branch (`feat/…`, `fix/…`, `docs/…`, `chore/…`), push it, open a pull request. The pull request title is
  the commit message: a conventional-commit prefix and Vietnamese text (see Conventions). Squash merge.
- Keep a branch to one change and merge it soon; do not keep long-lived branches.
- To release: run `npm run test:release --workspace @twinlex/core` on the Mac (see Three tiers), then in a pull request set
  the same version in `apps/desktop/package.json` and `apps/desktop/src-tauri/Cargo.toml` and add a `## [X.Y.Z]` section to `CHANGELOG.md`, written for users: 3 to 5 highlights, then the rest under `### Chi tiết`
  (the update dialog shows the highlights and keeps the rest behind "Xem đầy đủ"). After it is merged, tag the merge commit
  `vX.Y.Z` and push the tag. The build refuses a commit that has no green `ci` run (the push of the merge commit to `main`
  provides it; if it is missing, start `ci` by hand on that commit and push the tag again). It checks that the tag, both
  versions and the changelog agree, builds the draft Release,
  and takes its notes from the changelog section. Read the `Release check` job (it must be green: every platform built,
  the files and `latest.json` keys are right), review the draft, then publish it. After publishing, download the public
  `latest.json` and check it has the macOS, Windows and Linux keys, and update an older install on each platform.
- If a platform has a serious problem after publishing: there is no going back to the old version for people who already
  updated (the updater only offers newer versions and `requireSignedVersion` stops an old file being relabelled), so fix it
  by releasing a newer patch version. All three platforms share one version number: macOS and Windows get the same app
  with a new number. To stop only Linux users from receiving a bad update meanwhile, remove the Linux key from the
  `latest.json` of the Release that is "latest": upload the corrected file under a temporary name, then rename it over
  `latest.json` with `PATCH /repos/OWNER/REPO/releases/assets/ID`. Do not use `gh release upload --clobber`: it deletes the file
  first, and for those seconds the update address answers 404 for every platform. Then say in the Release notes that the Linux
  files are known bad. A Linux user who checks for updates after the key is removed sees "this install cannot update itself",
  not a raw error. If Linux is red in CI and you do not want it to hold a release, remove its entry from the build matrix in a
  small pull request; the other platforms are not affected, and `Release check` then reports Linux as missing.
- The `Release check` job and a rollback have not been run on a real tag yet. Rehearse a release on a private test repository
  with its own signing key, not on this one: a tag here signs with the real key, and a draft cannot exercise the `latest`
  address.
- The update signing key is in the repository secrets (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`);
  its public half is in `tauri.conf.json`. Losing the key means installed apps can never update again.
- macOS builds are signed with a self-signed certificate (`Twinlex PDF Self-Signed`, repository secrets `MACOS_CERTIFICATE`,
  `MACOS_CERTIFICATE_PASSWORD`; the maintainer keeps a copy in `~/.config/twinlex-signing/`). macOS ties the privacy
  permissions a user has granted to this signature, so keep the same certificate. A new one makes every user grant them again,
  and needs its hash updated in the `Check the macOS app carries the release certificate` step of `build.yml`. The app is
  not notarized, so the first install still needs **Open Anyway**. Local builds and forks without the secrets are signed ad-hoc.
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
- In Vietnamese, on purpose: app UI strings (JSX, toasts, labels), CLI messages, logs and errors users see, the
  argparse help and the docstring of `packages/core/src/twinlex/cli.py` (it is the head of
  `twinlex --help`), LLM prompts in `packages/core/src/twinlex/prompts/` (their hashes are locked by a
  test), and the data tables `data/*.csv`.
- Working notes kept outside git (plans, reports, journals) may be in any language.
- Directives in comments (`# noqa`, `# type: ignore`, `// biome-ignore…`, `// @ts-…`, `#[allow]`) keep their
  directive; only the reason is translated.
- Commit messages use conventional-commit prefixes; their text is in Vietnamese.
- Anything that prints an error or a log line that could carry a key (a provider's 401 text, a request URL) goes through
  `config.redact()`; the tests that scan output for the key only catch the paths they run, so a new log line needs its own
  check.
