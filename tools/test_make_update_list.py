"""Tests for tools/make-update-list.py, which writes the list installed apps read to find a new version.

Not in the default pytest testpaths (tools/ is not collected); run it explicitly:

    pipx run pytest tools/test_make_update_list.py -q
"""

from __future__ import annotations

import base64
import importlib.util
from pathlib import Path

import pytest

spec = importlib.util.spec_from_file_location("make_update_list", Path(__file__).resolve().parent / "make-update-list.py")
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)

REPO, TAG = "owner/repo", "v0.5.0"
KEYS = {"darwin-aarch64", "darwin-aarch64-app", "windows-x86_64", "windows-x86_64-nsis", "linux-x86_64-appimage", "linux-x86_64-deb"}


def signature(version: str | None = "0.5.0") -> str:
    comment = "timestamp:1\tfile:x" + (f"\tversion:{version}" if version else "")
    return base64.b64encode(f"untrusted comment: x\nAAAA\ntrusted comment: {comment}\nBBBB\n".encode()).decode()


@pytest.fixture
def folder(tmp_path: Path) -> Path:
    for ending, keys in tool.PACKAGES.items():
        name = f"Twinlex.PDF_0.5.0{ending}"
        (tmp_path / name).write_bytes(b"x" * 7)
        if keys:
            (tmp_path / f"{name}.sig").write_text(signature() + "\n")
    return tmp_path


def make(folder: Path, check=lambda package, signature: ""):
    return tool.make(folder, REPO, TAG, check)


def test_a_complete_release_lists_every_platform(folder: Path):
    problems, platforms = make(folder)
    assert problems == [] and set(platforms) == KEYS
    assert platforms["linux-x86_64-deb"] == {
        "signature": signature(),
        "url": f"https://github.com/{REPO}/releases/download/{TAG}/Twinlex.PDF_0.5.0_amd64.deb",
        "size": 7,
    }


@pytest.mark.parametrize("name", ["_aarch64.dmg", "_x64-setup.exe", "_amd64.deb.sig"])
def test_a_missing_or_empty_file_is_reported(folder: Path, name: str):
    path = folder / f"Twinlex.PDF_0.5.0{name}"
    path.write_bytes(b"")
    assert make(folder)[0] == [f"missing or empty: {path.name}"]
    path.unlink()
    assert make(folder)[0] == [f"missing or empty: {path.name}"]


def test_a_file_nobody_asked_for_is_reported(folder: Path):
    (folder / "Twinlex.PDF_0.4.10_amd64.deb").write_bytes(b"x")
    assert make(folder)[0] == ["not expected: Twinlex.PDF_0.4.10_amd64.deb"]


@pytest.mark.parametrize("version", ["0.4.10", None])
def test_a_signature_of_another_version_is_reported(folder: Path, version: str | None):
    (folder / "Twinlex.PDF_0.5.0_amd64.deb.sig").write_text(signature(version))
    assert make(folder)[0] == [f"Twinlex.PDF_0.5.0_amd64.deb.sig: signed for version {version}, not 0.5.0"]


def test_a_signature_that_does_not_fit_is_reported(folder: Path):
    problems, _ = make(folder, lambda package, _: "bad" if package.suffix == ".exe" else "")
    assert problems == ["Twinlex.PDF_0.5.0_x64-setup.exe.sig: bad"]


def test_the_key_is_the_one_in_the_app():
    key = tool.public_key(tool.KEY_FILE.read_text())
    assert len(base64.b64decode(key)) == 42  # 2 bytes of algorithm, 8 of key id, 32 of key
