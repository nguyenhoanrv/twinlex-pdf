"""BabelDOC files shipped with the core bundled in the app: the fonts of every translation, cmap and tiktoken tables (about 40 MB).

BabelDOC looks for them in `~/.cache/babeldoc` (fixed relative to the home directory, cannot be changed with an environment variable) and
downloads them when missing; before every translation it checks the full font set, so a single missing font is enough to make an offline
translation fail. The bundled core carries that set (`models/babeldoc` next to `launch.py`, path given in TWINLEX_BABELDOC_ASSETS) and
this module copies it into the cache.

Versions up to 0.4.10 linked the folders instead (symlinks, junctions on Windows). Those links must go: the `models` one leads nowhere
now that the app does not carry the layout model, and a font downloaded through the `fonts` one would be written into the signed app.
"""

from __future__ import annotations

import filecmp
import os
import shutil
from pathlib import Path

from filelock import FileLock

ASSETS_ENV = "TWINLEX_BABELDOC_ASSETS"
SUBFOLDERS = ("fonts", "cmap", "tiktoken")
LINKED_BEFORE = ("fonts", "models", "cmap", "tiktoken")


def _is_link(path: Path) -> bool:
    return path.is_symlink() or path.is_junction()


def _remove_link(path: Path) -> None:
    if path.is_junction():
        os.rmdir(path)  # removes the junction without touching the directory it points to
    else:
        path.unlink()


def _made_by_the_app(link: Path) -> bool:
    """A link to `<core>/models/babeldoc/<name>`. A user may have moved the cache to another disk with links of their own: those stay."""
    return Path(os.readlink(link)).parts[-3:-1] == ("models", "babeldoc")


def _copy_missing(source: Path, target: Path) -> int:
    """Copies the files of `source` that `target` lacks or has with other content (a damaged file, a font of another BabelDOC
    version). Each file appears under its name only when complete. Files that only `target` has are left alone."""
    target.mkdir(parents=True, exist_ok=True)
    copied = 0
    for file in source.iterdir():
        if not file.is_file():
            continue
        there = target / file.name
        if there.is_file() and filecmp.cmp(file, there, shallow=False):
            continue
        temp = target / f".{file.name}.copying"  # the lock means no other process is writing it
        try:
            shutil.copyfile(file, temp)
            os.replace(temp, there)
        finally:
            temp.unlink(missing_ok=True)
        copied += 1
    return copied


def copy_babeldoc_assets(cache: Path | None = None) -> int:
    """Removes the links older versions of the app left in BabelDOC's cache, and dead links, then copies the bundled files that are missing.
    Returns how many files were copied. Outside the app (the environment variable is not set) only the links are removed."""
    cache = cache or Path.home() / ".cache" / "babeldoc"
    root = os.environ.get(ASSETS_ENV)
    cache.mkdir(parents=True, exist_ok=True)
    with FileLock(cache / ".twinlex.lock"):
        for name in LINKED_BEFORE:
            link = cache / name
            if _is_link(link) and (not link.exists() or _made_by_the_app(link)):
                _remove_link(link)
        if not root:
            return 0
        return sum(_copy_missing(Path(root) / name, cache / name) for name in SUBFOLDERS if (Path(root) / name).is_dir())
