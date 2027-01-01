"""Well-known paths of the repository, independent of where the calling file lives.

The repository root is the nearest parent directory holding `uv.lock`, so the constants stay right when tests or
tools move to another directory (the monorepo move only has to update this file).
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path


def _repo_root() -> Path:
    here = Path(__file__).resolve()
    for parent in here.parents:
        if (parent / "uv.lock").is_file():
            return parent
    raise RuntimeError(f"no uv.lock above {here}")


REPO = _repo_root()
# Root of the Python core package (packages/core: pyproject.toml, packages/core/src/twinlex). Subprocesses of the core run with this
# as cwd.
CORE = REPO / "packages" / "core"
TESTS = CORE / "tests"
SUPPORT = TESTS / "support"
# Real documents (gitignored). Use the `sample` fixture, which skips when a file is missing.
SAMPLES = REPO / "samples"
# Fake OpenAI-compatible server. Use the `stub_llm` / `stub_module` fixtures instead of spawning it by hand.
STUB = SUPPORT / "stub_llm.py"
# Small committed PDFs shared with the golden check: text.pdf (2 pages), toc.pdf, scan.pdf, slides.pdf, ja.pdf.
FIXTURES = REPO / "tools" / "golden" / "fixtures"
# Data files of the old scripts (slide transcripts, Japanese TOC).
TEST_FIXTURES = TESTS / "fixtures"


def _rust_engine() -> str:
    """Builds the executable of packages/engine and returns its path."""
    manifest = REPO / "packages" / "engine" / "Cargo.toml"
    command = ["cargo", "build", "--release", "--locked", "--message-format=json-render-diagnostics", "--manifest-path", str(manifest)]
    messages = map(json.loads, subprocess.run(command, stdout=subprocess.PIPE, text=True, check=True).stdout.splitlines())
    return next(m["executable"] for m in messages if m.get("executable") and m["target"]["name"] == "twinlex")


# The command `twinlex` of the tests that run it as a program: the Python core, or with TWINLEX_TEST_ENGINE=rust the Rust engine, so that
# both pass the same tests. Read here, before the environment of the tests is cleaned of TWINLEX_*.
WITH_RUST = os.environ.get("TWINLEX_TEST_ENGINE") == "rust"
CLI = [_rust_engine()] if WITH_RUST else [sys.executable, "-m", "twinlex.cli"]
