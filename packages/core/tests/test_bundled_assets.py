"""Copying the BabelDOC files of the app into its cache, and removing the links older versions left there (twinlex/bundled_assets.py).

uv run pytest -q packages/core/tests/test_bundled_assets.py
"""

import os
import sys
from pathlib import Path

import pytest

from twinlex import bundled_assets

NAMES = bundled_assets.SUBFOLDERS


@pytest.fixture
def bundle(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    root = tmp_path / "Ứng dụng" / "core" / "models" / "babeldoc"
    for name in NAMES:
        (root / name).mkdir(parents=True)
        (root / name / "file").write_text(name)
    monkeypatch.setenv(bundled_assets.ASSETS_ENV, str(root))
    return root


@pytest.fixture
def cache(tmp_path: Path) -> Path:
    path = tmp_path / "Nguyễn Văn Ấ" / ".cache" / "babeldoc"
    path.mkdir(parents=True)
    return path


def link(target: Path, path: Path) -> None:
    """What versions up to 0.4.10 made: a junction on Windows, a symlink elsewhere."""
    if sys.platform == "win32":
        import _winapi

        _winapi.CreateJunction(str(target), str(path))
    else:
        path.symlink_to(target, target_is_directory=True)


def assert_copied(cache: Path) -> None:
    for name in NAMES:
        assert (cache / name / "file").read_text() == name
        assert not bundled_assets._is_link(cache / name)


def test_first_run_copies_and_the_next_one_does_nothing(bundle: Path, cache: Path) -> None:
    assert bundled_assets.copy_babeldoc_assets(cache) == len(NAMES)
    assert_copied(cache)
    assert bundled_assets.copy_babeldoc_assets(cache) == 0
    assert sorted(p.name for p in (cache / "fonts").iterdir()) == ["file"]


def test_links_into_a_deleted_app_are_replaced(bundle: Path, cache: Path, tmp_path: Path) -> None:
    gone = tmp_path / "gone" / "models" / "babeldoc"
    for name in bundled_assets.LINKED_BEFORE:
        (gone / name).mkdir(parents=True)
        link(gone / name, cache / name)
        (gone / name).rmdir()
    bundled_assets.copy_babeldoc_assets(cache)
    assert_copied(cache)
    assert not os.path.lexists(cache / "models")  # the layout model is downloaded into a real folder


def test_links_into_a_living_app_are_replaced_and_the_app_is_not_written(bundle: Path, cache: Path, tmp_path: Path) -> None:
    old = tmp_path / "old" / "models" / "babeldoc"
    for name in bundled_assets.LINKED_BEFORE:
        (old / name).mkdir(parents=True)
        (old / name / "old-file").write_text("old")
        link(old / name, cache / name)
    bundled_assets.copy_babeldoc_assets(cache)
    assert_copied(cache)
    assert not os.path.lexists(cache / "models")
    assert all([p.name for p in (old / name).iterdir()] == ["old-file"] for name in bundled_assets.LINKED_BEFORE)


def test_real_folders_and_links_of_the_user_are_kept(bundle: Path, cache: Path, tmp_path: Path) -> None:
    (cache / "fonts").mkdir()
    (cache / "fonts" / "another-font").write_text("mine")
    elsewhere = tmp_path / "another-disk"
    elsewhere.mkdir()
    link(elsewhere, cache / "models")
    bundled_assets.copy_babeldoc_assets(cache)
    assert (cache / "fonts" / "another-font").read_text() == "mine" and (cache / "fonts" / "file").read_text() == "fonts"
    assert bundled_assets._is_link(cache / "models")


@pytest.mark.parametrize("damaged", ["fo", "fontz"])
def test_damaged_file_is_replaced(bundle: Path, cache: Path, damaged: str) -> None:
    (cache / "fonts").mkdir()
    (cache / "fonts" / "file").write_text(damaged)
    assert bundled_assets.copy_babeldoc_assets(cache) == len(NAMES)
    assert_copied(cache)


def test_outside_the_app_only_the_old_links_go(cache: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv(bundled_assets.ASSETS_ENV, raising=False)
    old = tmp_path / "old" / "models" / "babeldoc" / "fonts"
    old.mkdir(parents=True)
    link(old, cache / "fonts")
    assert bundled_assets.copy_babeldoc_assets(cache) == 0
    assert not os.path.lexists(cache / "fonts") and old.is_dir()
