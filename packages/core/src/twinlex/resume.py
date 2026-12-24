"""Partial work of a failed or cancelled run, so the rerun does not pay for the LLM twice.

The file `.resume.json` lives in the real output folder (not the temporary folder of an append or rebuild, which is deleted on failure):
  {"version", "fingerprint", "items": {source_key: {"src", "out", "reviews"?}}, "summary": pass 0's summary answer text | null,
   "chunks": {sha1 of the text chunk: [[term, translation], ...]},
   "stopped": error code of the model calls (`llm.LLMError.code`) that ended the run | null,
   "models": [models of earlier runs whose work is in the file]}
Finished paragraphs (after review and the guards) and finished glossary chunks are written incrementally during the run. `reviews`
(present when the review pass changed the paragraph or a guard rejected it) are the changed/rejected lines of review.jsonl, without a
run_id: a rerun that uses this paragraph writes them again under the new run_id, so the translation's Report (Báo cáo) still has every
review of the part finished before the interruption. A later run with the same fingerprint (PDF, pages, glossary, term edits, model,
review pass, version) reuses them before calling the LLM; a different fingerprint or "Retranslate from scratch" (Dịch lại từ đầu)
drops the file. A finished run deletes it.

One exception: when failed model calls ended the run (`stopped`: no quota or money left, a refused key or sign-in, an outage...), the
user's way out can be another model, so the next run may use different models and still takes over everything; only the missing part is
translated by the new model. Work that several models have done already (`models`) can change model again, however the last run ended:
going back to the first one must not lose it. Otherwise, after a cancel or another error, it is taken over only with the same models.
"""

import hashlib
import json
import threading
import time
from pathlib import Path

from .memory import atomic_write_text

FILE_NAME = ".resume.json"
VERSION = 1
MODEL_KEYS = ("glossary_model", "review_model", "model")  # of the fingerprint; the translation model last, see `all_models`
SAVE_EVERY_S = 1.0  # rewriting the file on every add is O(n²) for a long book; failure or cancel always writes last (`save(force=True)`)


def _clean_item(v: dict) -> dict:
    """An entry read from the file: keeps src, out and the review lines that are objects (drops run_id if the file happens to have it)."""
    item: dict = {"src": v["src"], "out": v["out"]}
    reviews = v.get("reviews")
    if isinstance(reviews, list):
        kept = [{k: x for k, x in r.items() if k != "run_id"} for r in reviews if isinstance(r, dict)]
        if kept:
            item["reviews"] = kept
    return item


def chunk_key(text: str) -> str:
    return hashlib.sha1(text.encode("utf-8")).hexdigest()


def _without_models(fingerprint: object) -> object:
    return {k: v for k, v in fingerprint.items() if k not in MODEL_KEYS} if isinstance(fingerprint, dict) else fingerprint


def _models_of(fingerprint: dict) -> list[str]:
    return [m for k in MODEL_KEYS if isinstance(m := fingerprint.get(k), str)]


class ResumeStore:
    """Safe to call from many threads (the proxy and pass 0 run in parallel)."""

    def __init__(self, home: Path, fingerprint: dict):
        self.path = home / FILE_NAME
        self.fingerprint = fingerprint
        self._items: dict[str, dict] = {}
        self._chunks: dict[str, list[list[str]]] = {}
        self._summary: str | None = None
        self.stopped: str | None = None  # error code when failed model calls end this run
        self.earlier_models: list[str] = []  # models of earlier runs whose work this run took over, when they differ from this run's
        self._lock = threading.Lock()
        self._io_lock = threading.Lock()
        self._dirty = False
        self._saved_at = 0.0

    def open(self, fresh: bool = False) -> int:
        """Loads partial work with the same fingerprint (apart from the models where they may change, see `_takes_over`); a different
        fingerprint, a broken file, or `fresh` deletes the file. Returns the number of paragraphs loaded."""
        data = None
        if not fresh:
            try:
                data = json.loads(self.path.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                data = None
        if not isinstance(data, dict) or data.get("version") != VERSION or not self._takes_over(data):
            self.discard()
            return 0
        items = data.get("items")
        items = items if isinstance(items, dict) else {}
        chunks = data.get("chunks")
        chunks = chunks if isinstance(chunks, dict) else {}
        with self._lock:
            self._items = {
                k: _clean_item(v)
                for k, v in items.items()
                if isinstance(v, dict) and isinstance(v.get("src"), str) and isinstance(v.get("out"), str)
            }
            self._chunks = {
                k: [[str(p[0]), str(p[1])] for p in v if isinstance(p, list) and len(p) == 2]
                for k, v in chunks.items()
                if isinstance(v, list)
            }
            self._summary = data["summary"] if isinstance(data.get("summary"), str) else None
            models = data.get("models")
            earlier = [m for m in models if isinstance(m, str)] if isinstance(models, list) else []
            if data["fingerprint"] != self.fingerprint:
                earlier += _models_of(data["fingerprint"])
            self.earlier_models = list(dict.fromkeys(earlier))
        return len(self._items)

    def _takes_over(self, data: dict) -> bool:
        saved = data.get("fingerprint")
        if saved == self.fingerprint:
            return True
        may_change = bool(data.get("stopped")) or bool(data.get("models"))
        return may_change and isinstance(saved, dict) and _without_models(saved) == _without_models(self.fingerprint)

    def all_models(self) -> list[str]:
        """Every model that has worked on this translation: those of the runs taken over, then this run's, its translation model last."""
        mine = _models_of(self.fingerprint)
        return [*(m for m in self.earlier_models if m not in mine), *dict.fromkeys(m for m in mine if m != mine[-1]), mine[-1]]

    def stop(self, code: str) -> None:
        """Records why the run ends, so that `save` lets the next run go on with another model."""
        with self._lock:
            self.stopped = code
            self._dirty = True

    def __len__(self) -> int:
        return len(self._items)

    def get(self, key: str) -> str | None:
        item = self._items.get(key)
        return item["out"] if item else None

    def reviews(self, key: str) -> list[dict]:
        """The review lines (changed/rejected, without run_id) of a finished paragraph; [] if none."""
        item = self._items.get(key)
        return list(item.get("reviews", [])) if item else []

    def put(self, key: str, src: str, out: str, reviews: list[dict] | None = None) -> None:
        """Records a finished paragraph. Empty `reviews` with an unchanged translation keeps the existing review lines (the memory
        top-up path writes the same translation again without a review pass); a changed translation drops the old review lines, which
        no longer apply."""
        with self._lock:
            old = self._items.get(key)
            item: dict = {"src": src, "out": out}
            if reviews:
                item["reviews"] = [dict(r) for r in reviews]
            elif old and old.get("src") == src and old.get("out") == out and old.get("reviews"):
                item["reviews"] = old["reviews"]
            if old != item:
                self._items[key] = item
                self._dirty = True

    def chunk(self, text: str) -> list[tuple[str, str]] | None:
        pairs = self._chunks.get(chunk_key(text))
        return None if pairs is None else [(s, t) for s, t in pairs]

    def put_chunk(self, text: str, pairs: list[tuple[str, str]]) -> None:
        with self._lock:
            self._chunks[chunk_key(text)] = [[s, t] for s, t in pairs]
            self._dirty = True

    def summary(self) -> str | None:
        return self._summary

    def put_summary(self, answer: str) -> None:
        with self._lock:
            self._summary = answer
            self._dirty = True

    def save(self, force: bool = False) -> None:
        """Writes to the file if anything changed; without `force`, at most once every SAVE_EVERY_S seconds."""
        with self._io_lock:
            with self._lock:
                if not self._dirty or (not force and time.monotonic() - self._saved_at < SAVE_EVERY_S):
                    return
                payload = json.dumps(
                    {
                        "version": VERSION,
                        "fingerprint": self.fingerprint,
                        "items": self._items,
                        "summary": self._summary,
                        "chunks": self._chunks,
                        "stopped": self.stopped,
                        "models": self.earlier_models,
                    },
                    ensure_ascii=False,
                )
                self._dirty = False
                self._saved_at = time.monotonic()
            try:
                atomic_write_text(self.path, payload)
            except BaseException:
                with self._lock:
                    self._dirty = True
                raise

    def discard(self) -> None:
        with self._lock:
            self._items, self._chunks, self._summary, self._dirty = {}, {}, None, False
            self.stopped, self.earlier_models = None, []
        self.path.unlink(missing_ok=True)
