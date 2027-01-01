# Golden check

`golden.py` answers one question: does the pipeline still write exactly what it wrote when the baseline was
last recorded (an intended change, such as a new BabelDOC version, records it again)?
It drives the command `twinlex` against the fake LLM server (`packages/core/tests/support/stub_llm.py`), so it costs nothing. See the
docstring of `golden.py` for the cases and the normalisation rules.

```sh
uv run python tools/golden/golden.py compare          # exit 0 = same as the baseline of this platform
uv run python tools/golden/golden.py compare --only text --keep /tmp/snap   # one fixture, keep the fresh snapshot
uv run python tools/golden/golden.py compare --engine rust   # the Rust engine (built first) against the same baseline; needs cargo
uv run python tools/golden/golden.py record           # overwrite the baseline (only for an intended change)
uv run python tools/check-no-personal-data.py         # run before committing a baseline
```

A full macOS run takes about 4 minutes.

With `--engine rust` the engine translates everything (`TWINLEX_ENGINE=rust`). Its differences from the Python baseline are known: `glossary_sha256`
is new, `requests` does not count pdf2zh_next's two "Hello" probes, `chars` counts a line break once, and the places of the translated text
differ a little. On `scan`, the glossary report names the PDF itself and not its copy with text, and one formula has its spaces elsewhere in
two requests. Otherwise `requests.json`, `translations.json` and every `source_key` must be the same.

The engine has a check of its own, which needs no Python: `packages/engine/tests/runs/golden.rs`, on the same `text` and `toc` documents.
It takes the place of this one when the Python core goes.

## Layout

- `fixtures/*.pdf`: committed bytes, built once by `make-fixtures.py`. Do not rebuild them casually: another PyMuPDF
  version may write other bytes, and every baseline would have to be recorded again.
- `baseline-darwin/`: all five fixtures, recorded on macOS (Apple Vision reads image pages).
- `baseline-linux/`: `text`, `toc`, `ja` only (no image pages), recorded in a `linux/amd64` container, the same
  architecture as GitHub's `ubuntu-latest`. For these three fixtures, the Linux and macOS baselines were identical
  when they were recorded.
- `<fixture>/<case>/`: `out/` holds every file of the output directory except `run.log` (PDFs as text per page,
  CSV as text), plus `events.json` (the `--progress-json` stream) and `requests.json` (the request bodies the stub got).

## Recording the Linux baseline without a Linux machine

The Linux baseline was recorded with Docker on macOS:

```sh
src=$(mktemp -d) && git archive HEAD | tar -x -C "$src"   # tracked files only: no .venv, samples/ or node_modules
(cd packages/gateway && bun scripts/build.ts --target bun-linux-x64-baseline --outfile "$src/packages/gateway/dist/twinlex-gateway")
docker run --rm --platform linux/amd64 -v "$src":/src:ro -v "$HOME/.cache/babeldoc":/seed:ro -v "$PWD/tools/golden":/out \
  python:3.12-slim-bookworm bash -euc '
    pip install -q uv && cp -r /src /work && cd /work
    mkdir -p /root/.cache/babeldoc && cp -r /seed/models /seed/fonts /seed/cmap /seed/tiktoken /root/.cache/babeldoc/
    uv sync --frozen -q && uv run python tools/golden/golden.py record --baseline /out/baseline-linux'
```

`/seed` gives the container the BabelDOC layout model and fonts that a fresh machine would otherwise download.
In CI, `compare` runs on the runner itself; the BabelDOC assets are downloaded or restored from the cache.
