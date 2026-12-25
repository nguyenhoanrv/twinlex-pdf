"""The child process BabelDOC runs in, started while the glossary is still being extracted (packages/core/src/twinlex/babeldoc_child.py)."""

import multiprocessing
import os
import subprocess
import sys
import time
from types import SimpleNamespace

import pytest

from twinlex import babeldoc_child
from twinlex.pipeline.steps import translate


@pytest.fixture
def pdf2zh(monkeypatch):
    """pdf2zh_next's module, put back as it was after the test."""
    from pdf2zh_next import high_level as module

    monkeypatch.setattr(module, "_translate_wrapper", module._translate_wrapper)
    monkeypatch.setattr(module, "multiprocessing", multiprocessing)
    yield module
    babeldoc_child.discard()


def test_prepared_child_gets_the_pipes_queue_and_translation_pdf2zh_asks_for(pdf2zh):
    babeldoc_child.prepare()
    child = babeldoc_child._waiting
    assert child is not None and child.process.is_alive()
    babeldoc_child.install()
    mp = pdf2zh.multiprocessing
    assert mp is child and babeldoc_child._waiting is None
    progress, _ = mp.Pipe(duplex=False)
    _, cancel = mp.Pipe(duplex=False)
    mp.Queue()
    process = mp.Process(target=pdf2zh._translate_wrapper, args=("not settings", "book.pdf", None, None, None))
    process.start()
    assert progress.poll(60)  # the child has taken the translation: it reports that these are no settings
    assert "is not SettingsModel" in str(progress.recv())
    cancel.close()
    process.join(timeout=10)
    assert process.exitcode is not None


def test_without_a_living_child_pdf2zh_starts_its_own(pdf2zh):
    babeldoc_child.prepare()
    child = babeldoc_child._waiting
    child.process.kill()
    child.process.join(timeout=5)
    babeldoc_child.install()
    assert pdf2zh.multiprocessing is multiprocessing
    babeldoc_child.install()
    assert pdf2zh.multiprocessing is multiprocessing


def test_child_of_a_run_that_ends_before_translating_is_stopped_at_once(pdf2zh):
    babeldoc_child.prepare()
    process = babeldoc_child._waiting.process
    start = time.monotonic()
    babeldoc_child.discard()
    assert not process.is_alive() and time.monotonic() - start < 3
    babeldoc_child.discard()


def test_first_translation_on_a_machine_finds_its_caches_ready(tmp_path):
    """Both processes open the caches at the same time: the files must be in WAL mode before, and be the ones the libraries use."""
    code = """
from pathlib import Path
from twinlex import babeldoc_child
caches = lambda: sorted(p for p in (Path.home() / ".cache").rglob("*.db"))
babeldoc_child._create_caches()
made = caches()
assert len(made) == 2 and all(p.read_bytes()[18:20] == bytes([2, 2]) for p in made), made
import pdf2zh_next.high_level
assert caches() == made, caches()
"""
    home = {"HOME": str(tmp_path), "USERPROFILE": str(tmp_path)}
    done = subprocess.run([sys.executable, "-c", code], env={**os.environ, **home}, capture_output=True, text=True, timeout=120)
    assert done.returncode == 0, done.stderr[-2000:]


def test_image_only_document_needs_no_child(monkeypatch):
    monkeypatch.setattr(babeldoc_child, "prepare", lambda: pytest.fail("prepared"))
    translate.prepare(SimpleNamespace(image_pages=[1, 2], text_pages=[]))


def test_translation_stage_tells_how_many_paragraphs_are_done():
    assert translate.stage_message("Translate Paragraphs", 0, 140) == "AI đang dịch: 0/140 đoạn"
    assert translate.stage_message("Save PDF", 1, 1) == "Đang ghi PDF"
    assert translate.stage_message("Something new", None, None) == "Something new"
