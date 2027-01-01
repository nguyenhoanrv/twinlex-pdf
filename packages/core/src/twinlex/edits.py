"""User edits, applied on EVERY run: per-paragraph translations (`overrides.json`) and terms (`glossary-user.csv`).

Only the app writes these two files (through typed Rust commands); the core reads them. They sit next to the translation, so neither
pass 0 nor `--ignore-cache` overwrites them.

  overrides.json     {"version": 1, "items": {paragraph_id: {"source_key", "src_text", "translation"}}}
                     `source_key` is the key of the source text the proxy receives (see memory.source_key); `src_text` is only
                     there so a person reading the file understands it.
  glossary-user.csv  source,target,tgt_lng (same format as pass 0's glossary); each row is a term the user edited or added.
  glossary-user.applied.json  snapshot of the user table at the last successful run, so the next rebuild knows which terms changed.
"""

import csv
import json
from pathlib import Path

from .contracts.glossary_user_applied import AppliedGlossaryFile
from .contracts.overrides import OverrideItem
from .contracts_io import dump, field_valid
from .glossary import norm
from .memory import atomic_write_text
from .review import override_problem  # noqa: F401 - the hand-edit guard lives in review.py because the proxy uses it too
from .term_match import contains

OVERRIDES_FILE = "overrides.json"
USER_GLOSSARY_FILE = "glossary-user.csv"
APPLIED_FILE = "glossary-user.applied.json"


def _override_usable(it: object) -> bool:
    """The entry has both fields the core uses (`source_key`, `translation`) with the schema's types. `src_text` is only for people reading
    the file, so it is not checked."""
    return isinstance(it, dict) and all(field_valid(OverrideItem, name, it.get(name)) for name in ("source_key", "translation"))


def load_overrides(out_dir: Path, sources: dict[str, str] | None = None) -> tuple[dict[str, str], list[dict]]:
    """(source_key -> translation, rejected entries). `sources` (key -> source text with placeholders, from the translation memory) is used
    for the guards; without a source text the entry is accepted unchecked (the app checked it before saving). A missing or broken file
    means no overrides."""
    try:
        data = json.loads((out_dir / OVERRIDES_FILE).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}, []
    items = data.get("items") if isinstance(data, dict) else None
    if not isinstance(items, dict):
        return {}, []
    accepted: dict[str, str] = {}
    rejected: list[dict] = []
    for pid, it in items.items():
        if not _override_usable(it):
            rejected.append({"id": str(pid), "reason": "mục sai dạng"})
            continue
        key, text = it["source_key"], it["translation"].strip()
        reason = override_problem((sources or {}).get(key), text)
        if reason:
            rejected.append({"id": str(pid), "reason": reason})
        else:
            accepted[key] = text
    return accepted, rejected


def ids_by_key(out_dir: Path) -> dict[str, str]:
    """source_key -> paragraph id in overrides.json, to report rejected edits by the paragraph id the user sees."""
    try:
        items = json.loads((out_dir / OVERRIDES_FILE).read_text(encoding="utf-8")).get("items", {})
        return {
            it["source_key"]: str(pid)
            for pid, it in items.items()
            if isinstance(it, dict) and field_valid(OverrideItem, "source_key", it.get("source_key"))
        }
    except (OSError, ValueError, AttributeError):
        return {}


def load_user_glossary(out_dir: Path) -> dict[str, tuple[str, str]]:
    """norm(source) -> (source, target) from `glossary-user.csv`; empty when missing or broken."""
    path = out_dir / USER_GLOSSARY_FILE
    terms: dict[str, tuple[str, str]] = {}
    try:
        with open(path, encoding="utf-8-sig", newline="") as f:
            for row in csv.DictReader(f):
                src, tgt = (row.get("source") or "").strip(), (row.get("target") or "").strip()
                if src and tgt:
                    terms[norm(src)] = (src, tgt)
    except (OSError, csv.Error, UnicodeDecodeError):
        return {}
    return terms


def merge_glossary(base_csv: Path, user: dict[str, tuple[str, str]], out_csv: Path) -> int:
    """Writes the effective table = pass 0's table (`base_csv`) with the user's rows overriding the same terms and adding new terms. Returns
    the row count."""
    rows: dict[str, tuple[str, str]] = {}
    try:
        with open(base_csv, encoding="utf-8-sig", newline="") as f:
            for row in csv.DictReader(f):
                src, tgt = (row.get("source") or "").strip(), (row.get("target") or "").strip()
                if src and tgt:
                    rows[norm(src)] = (src, tgt)
    except OSError:
        pass
    rows.update(user)
    out_csv.parent.mkdir(parents=True, exist_ok=True)
    with open(out_csv, "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["source", "target", "tgt_lng"])
        for src, tgt in rows.values():
            w.writerow([src, tgt, "vi"])
    return len(rows)


def changed_terms(current: dict[str, tuple[str, str]], applied: dict[str, tuple[str, str]]) -> list[str]:
    """Source terms changed since the previous run: newly added, translation changed, or removed from the user table."""
    changed = [src for key, (src, tgt) in current.items() if key not in applied or applied[key][1] != tgt]
    removed = [src for key, (src, _) in applied.items() if key not in current]
    return changed + removed


def load_applied(out_dir: Path) -> dict[str, tuple[str, str]]:
    """The user table of the last successful run: norm(source) -> (source, target).

    Read by hand rather than through `AppliedTerm`: an entry with both keys is accepted, and non-string values are converted with `str()`
    (the generated model requires strings; using it would make the reader stricter than it is now)."""
    try:
        data = json.loads((out_dir / APPLIED_FILE).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(data, dict):
        return {}
    return {
        str(k): (str(v["source"]), str(v["target"])) for k, v in data.items() if isinstance(v, dict) and "source" in v and "target" in v
    }


def save_applied(out_dir: Path, current: dict[str, tuple[str, str]]) -> None:
    snapshot = AppliedGlossaryFile.model_validate({k: {"source": s, "target": t} for k, (s, t) in current.items()})
    atomic_write_text(out_dir / APPLIED_FILE, dump(snapshot, indent=1))


def pending_keys(out_dir: Path, records: list[dict], memory) -> set[str]:
    """`source_key` of the paragraphs whose translation in the PDF differs from what it should be, following exactly the app's
    own rule (`changes` of apps/desktop/src/edits/pending.rs):
    - a paragraph with a valid hand edit whose map `dst_raw` differs from the edit (an edit already applied does not count);
    - a paragraph with no edit any more (the machine translation was restored) whose `dst_raw` differs from the translation memory,
      or that the memory does not have;
    - a paragraph whose source text contains a term changed since the last successful run (same comparison as
      `TranslationMemory.drop_matching`).
    Edits rejected by a guard do not count (a rebuild could not apply them either)."""
    by_key: dict[str, list[dict]] = {}
    for r in records:
        by_key.setdefault(r["source_key"], []).append(r)
    accepted, _ = load_overrides(out_dir, memory.sources())
    overridden = set(ids_by_key(out_dir))
    keys: set[str] = set()
    for key, translation in accepted.items():
        # some paragraph with this source text does not carry the edit yet
        if any(translation.strip() != str(r["dst_raw"]).strip() for r in by_key.get(key, [])):
            keys.add(key)
    for key, rows in by_key.items():
        if key in overridden:
            continue
        machine = memory.get(key)
        # restored: no paragraph carries the machine translation any more. Several paragraphs with the same source text but different
        # machine translations (BabelDOC sent two identical requests at once) are not a user change: one paragraph matching the memory is
        # enough.
        # not in the memory: it had an edit when it was last translated, so a model has to be asked; one that stands there in the source
        # language was refused by the model and is no change
        expected = machine if machine is not None else rows[0]["src_raw"]
        if all(expected.strip() != str(r["dst_raw"]).strip() for r in rows):
            keys.add(key)
    terms = changed_terms(load_user_glossary(out_dir), load_applied(out_dir))
    if terms:
        keys.update(key for key, rows in by_key.items() if contains(str(rows[0]["src_raw"]), terms))
    return keys


def affected_pages(out_dir: Path, records: list[dict], memory) -> set[int]:
    """The pages (1-based) to rebuild: every page with a paragraph in `pending_keys`. Edits are keyed by source text, so other paragraphs
    with the same `source_key` (running headers, footers) and their pages are included too."""
    keys = pending_keys(out_dir, records, memory)
    return {r["page"] for r in records if r["source_key"] in keys}
