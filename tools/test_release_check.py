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
    "Twinlex.PDF_0.1.2_amd64.deb.sig",
    "latest.json",
]


def manifest(*keys):
    return {"version": "0.1.2", "platforms": {k: dict(ENTRY) for k in keys}}


KEYS = ("darwin-aarch64", "windows-x86_64", "linux-x86_64-appimage", "linux-x86_64-deb")


def run(assets=ASSETS, keys=KEYS, arm64=False, signatures=None):
    return release_check.check(assets, manifest(*keys), REPO, TAG, arm64, signatures or {})


def test_a_complete_release_passes_untouched():
    problems, corrected, fixed = run()
    assert problems == [] and fixed == []
    assert set(corrected["platforms"]) == set(KEYS)


def test_keys_another_kind_of_install_could_follow_are_removed():
    problems, corrected, fixed = run(keys=(*KEYS, "linux-x86_64", "linux-x86_64-rpm"))
    assert problems == []
    assert set(corrected["platforms"]) == set(KEYS)
    assert len(fixed) == 2


def test_a_lost_linux_key_is_rebuilt_from_its_sig():
    signatures = {"Twinlex.PDF_0.1.2_amd64.AppImage": "abc", "Twinlex.PDF_0.1.2_amd64.deb": "def"}
    problems, corrected, fixed = run(keys=("darwin-aarch64", "windows-x86_64"), signatures=signatures)
    assert problems == [] and len(fixed) == 2
    for key, name, signature in (("linux-x86_64-appimage", "amd64.AppImage", "abc"), ("linux-x86_64-deb", "amd64.deb", "def")):
        entry = corrected["platforms"][key]
        assert entry["signature"] == signature
        assert entry["url"] == f"https://github.com/{REPO}/releases/download/{TAG}/Twinlex.PDF_0.1.2_{name}"


def test_a_lost_key_with_no_sig_to_rebuild_it_from_is_a_problem():
    problems, _, _ = run(keys=("darwin-aarch64", "windows-x86_64"))
    assert any("linux-x86_64-appimage" in p for p in problems) and any("linux-x86_64-deb" in p for p in problems)


def test_a_deb_without_its_sig_is_reported():
    problems, _, _ = run(assets=[a for a in ASSETS if not a.endswith(".deb.sig")])
    assert any("_amd64.deb.sig" in p for p in problems)


def test_a_missing_platform_is_reported():
    problems, _, _ = run(assets=[a for a in ASSETS if "setup.exe" not in a], keys=("darwin-aarch64", "linux-x86_64-appimage", "linux-x86_64-deb"))
    assert any("Windows" in p for p in problems)
    assert any("windows-x86_64" in p for p in problems)


def test_arm64_is_required_only_when_asked_for():
    assert run()[0] == []
    problems, _, _ = run(arm64=True)
    assert any("Linux arm64" in p for p in problems) and any("linux-aarch64-deb" in p for p in problems)
    names = ("aarch64.AppImage", "aarch64.AppImage.sig", "arm64.deb", "arm64.deb.sig")
    assets = ASSETS + [f"Twinlex.PDF_0.1.2_{n}" for n in names]
    assert run(assets=assets, keys=(*KEYS, "linux-aarch64-appimage", "linux-aarch64-deb"), arm64=True)[0] == []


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
