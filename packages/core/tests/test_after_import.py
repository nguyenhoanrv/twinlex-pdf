"""`after_import`: patches run right after a module loads, once, and never load it themselves."""

import sys

import pytest

from twinlex.after_import import _finder, after_import


@pytest.fixture
def fresh_module(tmp_path, monkeypatch):
    """A module that exists on disk and is not imported yet; the registration is undone after the test."""
    (tmp_path / "patched_example.py").write_text("value = 1\n", encoding="utf-8")
    monkeypatch.syspath_prepend(str(tmp_path))
    yield "patched_example"
    sys.modules.pop("patched_example", None)
    _finder.patches.pop("patched_example", None)


def test_patches_run_when_the_module_loads(fresh_module):
    seen = []
    after_import(fresh_module, lambda m: seen.append(m.value))
    after_import(fresh_module, lambda m: setattr(m, "value", 2))
    assert seen == [] and fresh_module not in sys.modules  # registering loads nothing

    import patched_example  # pyright: ignore[reportMissingImports] - written by the fixture

    assert seen == [1] and patched_example.value == 2


def test_module_already_loaded_is_patched_at_once(fresh_module):
    import patched_example  # pyright: ignore[reportMissingImports] - written by the fixture

    after_import(fresh_module, lambda m: setattr(m, "value", 3))
    assert patched_example.value == 3
