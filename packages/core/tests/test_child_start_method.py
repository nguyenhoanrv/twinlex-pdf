"""How the translation children start: by forkserver on Linux, on macOS with a malloc that gives freed memory back, and always with the
changes to BabelDOC installed."""

import json
import multiprocessing
import os
import subprocess
import sys

import pytest

from support.books import synthetic_book
from twinlex.pipeline.steps import translate


@pytest.fixture
def started(monkeypatch):
    """Methods the code asked multiprocessing for, without changing this test process's real start method."""
    calls: list[tuple[str, bool]] = []
    monkeypatch.setattr(multiprocessing, "set_start_method", lambda method, force=False: calls.append((method, force)))
    return calls


def test_linux_uses_forkserver(monkeypatch, started):
    monkeypatch.setattr(translate.sys, "platform", "linux")
    translate.use_safe_child_start_method()
    assert started == [("forkserver", True)]


@pytest.mark.parametrize("platform", ["darwin", "win32"])
def test_other_platforms_keep_their_default(monkeypatch, started, platform):
    monkeypatch.setattr(translate.sys, "platform", platform)
    translate.use_safe_child_start_method()
    assert started == []


@pytest.mark.parametrize(("platform", "before", "after"), [("darwin", None, "0"), ("darwin", "1", "1"), ("linux", None, None)])
def test_children_return_freed_memory_on_macos(monkeypatch, platform, before, after):
    monkeypatch.setattr(translate.sys, "platform", platform)
    monkeypatch.setenv("MallocLargeCache", before or "")
    if before is None:
        monkeypatch.delenv("MallocLargeCache")
    translate.let_children_return_memory()
    assert os.environ.get("MallocLargeCache") == after


@pytest.mark.slow
def test_child_has_the_babeldoc_changes_whatever_the_main_program(stub_llm, tmp_path):
    """The main program is `python -c`, which a spawned child does not run again: the child must import `twinlex` by itself. Without that
    BabelDOC runs unchanged there, and the paragraph map has no data."""
    out, stub = tmp_path / "out", stub_llm(log=True)
    code = "from twinlex.cli import main; main()"
    args = ["translate", str(synthetic_book(tmp_path).pdf), "--pages", "1", "--out", str(out)]
    args += ["--model", "openai/stub", "--api-base", stub.url, "--env-file", os.devnull]
    env = {**os.environ, "OPENAI_API_KEY": "stub"}
    run = subprocess.run([sys.executable, "-c", code, *args], capture_output=True, text=True, env=env, cwd=tmp_path)
    assert run.returncode == 0, run.stderr[-2000:]
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    assert not result.get("paragraph_map_error")
    assert json.loads((out / "paragraphs.json").read_text(encoding="utf-8"))["paragraphs"]
    # pdf2zh_next tests the connection twice before it starts; the glossary has just shown that the model answers
    assert stub.requests() and not any("Translate" in str(r) and str(r).rstrip("'}] ").endswith("Hello") for r in stub.requests())
