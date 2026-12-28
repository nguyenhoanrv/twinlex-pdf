"""Linking the bundled BabelDOC folders into its cache (twinlex/bundled_assets.py). Real junctions are covered on Windows by
tools/build-core/checks/bundled-core-check.py.

  uv run pytest -q packages/core/tests/test_bundled_assets.py
"""

from pathlib import Path

import pytest

from twinlex import bundled_assets


@pytest.fixture
def bundle(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    root = tmp_path / "bundle"
    for name in bundled_assets.SUBFOLDERS:
        (root / name).mkdir(parents=True)
        (root / name / "file").write_text(name)
    monkeypatch.setenv(bundled_assets.ASSETS_ENV, str(root))
    return root


@pytest.mark.parametrize(
    ("path", "expected"),
    [
        ("\\\\?\\C:\\Users\\a\\core", "C:\\Users\\a\\core"),
        ("\\\\?\\UNC\\host\\share\\core", "\\\\host\\share\\core"),
        ("C:\\Users\\a\\core", "C:\\Users\\a\\core"),
        ("\\\\host\\share\\core", "\\\\host\\share\\core"),
    ],
)
def test_junction_source_has_no_extended_prefix(path: str, expected: str) -> None:
    assert bundled_assets._without_extended_prefix(path) == expected


def test_dead_links_are_replaced(bundle: Path, tmp_path: Path) -> None:
    cache = tmp_path / "cache"
    cache.mkdir()
    for name in bundled_assets.SUBFOLDERS:
        (cache / name).symlink_to(tmp_path / "gone" / name, target_is_directory=True)
    assert bundled_assets.link_babeldoc_assets(cache) == list(bundled_assets.SUBFOLDERS)
    assert (cache / "tiktoken" / "file").read_text() == "tiktoken"


def test_link_that_does_not_open_is_not_left_behind(bundle: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    cache = tmp_path / "cache"
    monkeypatch.setattr(bundled_assets, "_make_link", lambda source, target: target.symlink_to(tmp_path / "gone"))
    assert bundled_assets.link_babeldoc_assets(cache) == []
    (cache / "tiktoken").mkdir(parents=True, exist_ok=True)  # what BabelDOC does on import: fails on a dead link
    assert (cache / "tiktoken").is_dir()
