"""How the translation children start: by forkserver on Linux, and on macOS with a malloc that gives freed memory back."""

import multiprocessing
import os

import pytest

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
