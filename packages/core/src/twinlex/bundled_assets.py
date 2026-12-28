"""BabelDOC models and fonts shipped with the core bundled in the app, so the first translation needs no network.

BabelDOC looks for fonts and the layout model in `~/.cache/babeldoc` (fixed relative to the home directory, cannot be changed
with an environment variable) and downloads them when missing; before every translation it checks the full font set, so a single
missing font is enough to make an offline translation fail. The bundled core carries that set (`models/babeldoc` next to
`launch.py`, path given in TWINLEX_BABELDOC_ASSETS) and this module links it into the cache: no copying (the set is about
130 MB), and no real directory the user already has is touched. macOS uses symlinks; Windows uses junctions, because creating a
symlink on Windows needs admin rights or Developer Mode, a junction does not.
"""

from __future__ import annotations

import logging
import os
import sys
from pathlib import Path

ASSETS_ENV = "TWINLEX_BABELDOC_ASSETS"
SUBFOLDERS = ("fonts", "models", "cmap", "tiktoken")

log = logging.getLogger(__name__)


def _is_link(path: Path) -> bool:
    return path.is_symlink() or path.is_junction()


def _remove_link(path: Path) -> None:
    if path.is_junction():
        os.rmdir(path)  # removes the junction without touching the directory it points to
    else:
        path.unlink()


def _without_extended_prefix(path: str) -> str:
    r"""`\\?\C:\x` -> `C:\x`, `\\?\UNC\host\x` -> `\\host\x`; any other path is returned as is.

    The app starts the core through a `\\?\` path on Windows (Tauri canonicalizes its own location) and `resolve()` keeps that prefix.
    CreateJunction puts `\??\` in front of whatever it gets, so a prefixed source makes a junction that leads nowhere, without an error."""
    if path.startswith("\\\\?\\UNC\\"):
        return "\\\\" + path[8:]
    return path.removeprefix("\\\\?\\")


def _make_link(source: Path, target: Path) -> None:
    if sys.platform == "win32":
        import _winapi

        _winapi.CreateJunction(_without_extended_prefix(str(source.resolve())), str(target))
    else:
        target.symlink_to(source, target_is_directory=True)


def link_babeldoc_assets(cache: Path | None = None) -> list[str]:
    """Link each subfolder of the bundled set into BabelDOC's cache; return the names of the folders just linked.

    A real subfolder already in the cache (from an earlier BabelDOC self-download) is kept as is. An old link pointing to a place
    that no longer exists (the app was moved or deleted) is re-linked; a link pointing to an existing place is kept. A new link that
    does not open (a junction cannot lead to a network drive) is removed: BabelDOC fails on a dead link, but downloads a missing folder.
    Does nothing when the environment variable is not set."""
    root = os.environ.get(ASSETS_ENV)
    if not root:
        return []
    cache = cache or Path.home() / ".cache" / "babeldoc"
    cache.mkdir(parents=True, exist_ok=True)
    linked = []
    for name in SUBFOLDERS:
        source, target = Path(root) / name, cache / name
        if not source.is_dir():
            continue
        if _is_link(target):
            if target.exists():
                continue
            _remove_link(target)
        elif target.exists():
            if name == "tiktoken" and not any(target.iterdir()):
                target.rmdir()  # BabelDOC creates this empty folder on load; if empty, replace it with the bundled set
            else:
                continue
        _make_link(source, target)
        if not target.is_dir():
            _remove_link(target)
            log.warning("cannot link %s to %s, BabelDOC will download it", target, source)
            continue
        linked.append(name)
    return linked
