"""Tests for tools/release-check.py (the pre-publish check of a draft Release).

Not in the default pytest testpaths (tools/ is not collected); run it explicitly:

    uv run pytest tools/test_release_check.py -q
"""

from __future__ import annotations

import importlib.util
from pathlib import Path

spec = importlib.util.spec_from_file_location("release_check", Path(__file__).resolve().parent / "release-check.py")
release_check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_check)

REPO, TAG = "owner/repo", "v0.1.2"
ENTRY = {"signature": "sig", "url": "https://example.test/x"}
ASSETS = [
    "Twinlex.PDF_0.1.2_aarch64.dmg",
    "Twinlex.PDF_aarch64.app.tar.gz",
    "Twinlex.PDF_aarch64.app.tar.gz.sig",
    "Twinlex.PDF_0.1.2_x64-setup.exe",
    "Twinlex.PDF_0.1.2_x64-setup.exe.sig",
    "Twinlex.PDF_0.1.2_amd64.AppImage",
    "Twinlex.PDF_0.1.2_amd64.AppImage.sig",
    "Twinlex.PDF_0.1.2_amd64.deb",
    "latest.json",
]


def manifest(*keys):
    return {"version": "0.1.2", "platforms": {k: dict(ENTRY) for k in keys}}


def run(assets=ASSETS, keys=("darwin-aarch64", "windows-x86_64", "linux-x86_64-appimage"), arm64=False, signatures=None):
    return release_check.check(assets, manifest(*keys), REPO, TAG, arm64, signatures or {})


def test_a_complete_release_passes_untouched():
    problems, corrected, fixed = run()
    assert problems == [] and fixed == []
    assert set(corrected["platforms"]) == {"darwin-aarch64", "windows-x86_64", "linux-x86_64-appimage"}


def test_keys_a_deb_install_could_follow_are_removed():
    keys = ("darwin-aarch64", "windows-x86_64", "linux-x86_64-appimage", "linux-x86_64", "linux-x86_64-deb")
    problems, corrected, fixed = run(keys=keys)
    assert problems == []
    assert set(corrected["platforms"]) == {"darwin-aarch64", "windows-x86_64", "linux-x86_64-appimage"}
    assert len(fixed) == 2


def test_a_lost_appimage_key_is_rebuilt_from_its_sig():
    problems, corrected, fixed = run(keys=("darwin-aarch64", "windows-x86_64"), signatures={"Twinlex.PDF_0.1.2_amd64.AppImage": "abc"})
    assert problems == []
    entry = corrected["platforms"]["linux-x86_64-appimage"]
    assert entry["signature"] == "abc"
    assert entry["url"] == f"https://github.com/{REPO}/releases/download/{TAG}/Twinlex.PDF_0.1.2_amd64.AppImage"
    assert fixed


def test_a_lost_key_with_no_sig_to_rebuild_it_from_is_a_problem():
    problems, _, _ = run(keys=("darwin-aarch64", "windows-x86_64"))
    assert any("linux-x86_64-appimage" in p for p in problems)


def test_a_missing_platform_is_reported():
    problems, _, _ = run(assets=[a for a in ASSETS if "setup.exe" not in a], keys=("darwin-aarch64", "linux-x86_64-appimage"))
    assert any("Windows" in p for p in problems)
    assert any("windows-x86_64" in p for p in problems)


def test_arm64_is_required_only_when_asked_for():
    assert run()[0] == []
    problems, _, _ = run(arm64=True)
    assert any("Linux arm64" in p for p in problems) and any("linux-aarch64-appimage" in p for p in problems)
    assets = ASSETS + ["Twinlex.PDF_0.1.2_aarch64.AppImage", "Twinlex.PDF_0.1.2_aarch64.AppImage.sig", "Twinlex.PDF_0.1.2_arm64.deb"]
    keys = ("darwin-aarch64", "windows-x86_64", "linux-x86_64-appimage", "linux-aarch64-appimage")
    assert run(assets=assets, keys=keys, arm64=True)[0] == []


def test_each_entry_gets_the_size_of_its_file():
    platforms = {
        "darwin-aarch64": {"signature": "s", "url": f"https://api.github.com/repos/{REPO}/releases/assets/11"},
        "linux-x86_64-appimage": {"signature": "s", "url": f"https://github.com/{REPO}/releases/download/{TAG}/Twinlex%20PDF.AppImage"},
        "windows-x86_64": {"signature": "s", "url": "https://example.test/khac.exe"},
    }
    assets = [{"name": "a.app.tar.gz", "id": 11, "size": 340}, {"name": "Twinlex PDF.AppImage", "id": 12, "size": 447}, {"name": "cu.exe", "id": 13}]
    added = release_check.add_sizes({"platforms": platforms}, assets)
    assert platforms["darwin-aarch64"]["size"] == 340 and platforms["linux-x86_64-appimage"]["size"] == 447
    assert "size" not in platforms["windows-x86_64"]
    assert len(added) == 2
    assert release_check.add_sizes({"platforms": platforms}, assets) == []


def test_api_addresses_become_public_download_addresses():
    api = f"https://api.github.com/repos/{REPO}/releases/assets"
    public = f"https://github.com/{REPO}/releases/download/{TAG}"
    platforms = {
        "darwin-aarch64": {"signature": "s", "url": f"{api}/11"},
        "windows-x86_64": {"signature": "s", "url": f"{public}/setup.exe"},
    }
    assets = [{"name": "Twinlex PDF.app.tar.gz", "id": 11}]
    problems, fixed = release_check.use_public_urls({"platforms": platforms}, assets, REPO, TAG)
    assert problems == [] and len(fixed) == 1
    assert platforms["darwin-aarch64"] == {"signature": "s", "url": f"{public}/Twinlex%20PDF.app.tar.gz"}
    assert platforms["windows-x86_64"]["url"] == f"{public}/setup.exe"


def test_an_api_address_with_no_asset_behind_it_is_a_problem():
    platforms = {"darwin-aarch64": {"signature": "s", "url": f"https://api.github.com/repos/{REPO}/releases/assets/99"}}
    problems, fixed = release_check.use_public_urls({"platforms": platforms}, [], REPO, TAG)
    assert fixed == [] and any("99" in p for p in problems)
