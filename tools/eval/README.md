# tools/eval

Translation quality experiments: the blind A/B evaluation (`blind-eval.py`, `blind-image-pages.py`), the seeded-error
and selectivity tests of the review pass (`review-seeded.py`, `review-selectivity.py`), the style checker
(`style-check.py`) and the cost table (`cost-table.py`). Each script's module docstring explains how to run it. Most
of them call a real model and cost money; their results are working notes kept outside git. The scripts stay in Python, with an
environment of their own (`pyproject.toml` here); models are asked and books are searched by the Rust engine, through its example
programs (`engine.py`), so they need cargo and a built gateway. See also
[the Evaluation section of docs/development.md](../../docs/development.md#evaluation).

- `book-retrieval.py` scores the search of a whole book, `time-stages.py` shows where the time of a translation goes, and
  `quantize-embedding-model.py` made the embedding model that the app downloads.
- `passages.json`: the sample passages, extracted from the PDFs in `samples/` (gitignored, dev machine only).
- `prompts/`: one prompt file per evaluated system.
- `outputs/`, `rounds/`: recorded results of past runs, kept as they were measured.

The `map` of some `outputs/*.json` files (for example `pdf-baseline.json`) still names translated PDFs under
`spike/out/...`: that directory was the local output folder of the old `spike/` scripts, which were removed from the
tree when the repository became a monorepo (they remain in git history). These files are historical records, so the
paths are left unchanged.
