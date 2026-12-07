"""Translation memory: the source text the proxy receives → the final translation (after review and the guards).

The proxy owns this memory. It writes `translations.json` after each request (temp file then rename, so a half-written file
is never read). Entries are keyed by `source_key`, the hash of the source text exactly as BabelDOC sends it (with `{vN}`
placeholders and `<style>` tags): two consecutive runs on the same PDF send the same source text, so the memory hits fully.
"""

import hashlib
import json
import os
import tempfile
import threading
from pathlib import Path

from .cjk import strip_cjk_spaces
from .contracts.translations import MemoryItem, TranslationMemoryFile
from .contracts_io import dump, valid

VERSION = 1


def source_key(text: str) -> str:
    """The key linking the source text the proxy receives to a paragraph in `paragraphs.json`: sha1, cut to 16 characters, of the
    `strip()`ped text."""
    return hashlib.sha1(text.strip().encode("utf-8")).hexdigest()[:16]


def atomic_write_text(path: Path, text: str) -> None:
    """Atomic file write: a temp file in the same folder, then a rename, so readers never see a half-written file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=path.name + ".", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(text)
        os.replace(tmp, path)
    except BaseException:
        Path(tmp).unlink(missing_ok=True)
        raise


class TranslationMemory:
    """In-process memory, optionally saved to `path`. Thread-safe."""

    def __init__(self, path: Path | None = None, source_lang: str = "en"):
        self.path = path
        self.source_lang = source_lang  # source language; a file in another language is not loaded (a file without the key is English)
        self.model: str | None = None  # the model that produced the translations (plain translation); rebuild ignores the model
        self._items: dict[str, dict[str, str]] = {}
        self._lock = threading.Lock()
        self._io_lock = threading.Lock()  # serialises both snapshot and write: an old snapshot must not overwrite a newer one
        self._dirty = False

    def __len__(self) -> int:
        return len(self._items)

    def get(self, key: str) -> str | None:
        item = self._items.get(key)
        return item["out"] if item else None

    def put(self, key: str, src: str, out: str) -> None:
        with self._lock:
            if self._items.get(key) != {"src": src, "out": out}:
                self._items[key] = {"src": src, "out": out}
                self._dirty = True

    def sources(self) -> dict[str, str]:
        return {k: v["src"] for k, v in self._items.items()}

    def drop_matching(self, terms: list[str]) -> int:
        """Deletes entries whose source text contains one of `terms` (case-insensitive). Returns the number deleted."""
        lowered = [
            strip_cjk_spaces(t).lower() for t in terms if t.strip()
        ]  # Japanese source text keeps spaces at line breaks: strip them on both sides
        with self._lock:
            doomed = [k for k, v in self._items.items() if any(t in strip_cjk_spaces(v["src"]).lower() for t in lowered)]
            for k in doomed:
                del self._items[k]
            self._dirty = self._dirty or bool(doomed)
        return len(doomed)

    def drop_keys(self, keys: set[str]) -> int:
        """Deletes the entries of `keys`. Returns the number deleted."""
        with self._lock:
            doomed = [k for k in keys if k in self._items]
            for k in doomed:
                del self._items[k]
            self._dirty = self._dirty or bool(doomed)
        return len(doomed)

    def keys_matching(self, terms: list[str]) -> set[str]:
        """Keys of the entries whose source text contains one of `terms` (case-insensitive), as `drop_matching` would delete."""
        lowered = [strip_cjk_spaces(t).lower() for t in terms if t.strip()]
        with self._lock:
            return {k for k, v in self._items.items() if any(t in strip_cjk_spaces(v["src"]).lower() for t in lowered)}

    def count_matching(self, terms: list[str]) -> int:
        """Number of entries whose source text contains one of `terms` (like `drop_matching` without deleting)."""
        lowered = [strip_cjk_spaces(t).lower() for t in terms if t.strip()]
        with self._lock:
            return sum(1 for v in self._items.values() if any(t in strip_cjk_spaces(v["src"]).lower() for t in lowered))

    def clear(self) -> None:
        with self._lock:
            self._items.clear()
            self._dirty = True

    def load(self, expect_model: str | None = None) -> bool:
        """Loads from `path`. A missing, broken or other-version file leaves the memory empty and returns False.
        With `expect_model` not None, only a file produced by exactly that model is accepted (the memory stands in for BabelDOC's
        per-model cache)."""
        if not self.path:
            return False
        try:
            data = json.loads(self.path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return False
        if not isinstance(data, dict) or data.get("version") != VERSION or not isinstance(data.get("items"), dict):
            return False
        if expect_model is not None and data.get("model") != expect_model:
            return False
        if (data.get("source_lang") or "en") != self.source_lang:
            return False
        items = {k: v for k, v in data["items"].items() if valid(MemoryItem, v)}  # broken entries are dropped one by one, others still used
        with self._lock:
            self._items = items
            self.model = data.get("model") if isinstance(data.get("model"), str) else None
            self._dirty = False
        return True

    def save(self, force: bool = False) -> None:
        """Writes to `path` if anything changed since the last write (`force`: write even if unchanged)."""
        if not self.path:
            return
        with self._io_lock:
            with self._lock:
                if not self._dirty and not force:
                    return
                snapshot = {
                    "version": VERSION,
                    "model": self.model,
                    "source_lang": self.source_lang,
                    "items": dict(self._items),
                }  # entries are never modified in place, only replaced
                self._dirty = False
            try:
                atomic_write_text(self.path, dump(TranslationMemoryFile.model_validate(snapshot)))
            except BaseException:
                with self._lock:
                    self._dirty = True  # a failed write means the next save must write again
                raise
