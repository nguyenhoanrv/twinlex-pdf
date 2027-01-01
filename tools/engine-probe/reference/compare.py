"""Compares a run of the probe with the Python reference after every stage: compare.py PYTHON_OUT RUST_OUT"""

import collections
import hashlib
import io
import json
import re
import sys
from pathlib import Path

import zstandard

STAGES = ["parser", "scan", "layout", "paragraph", "styles", "translation", "typesetting"]
RANDOM = {"debug_id"}


def load(path):
    data = path.read_bytes()
    if path.suffix == ".zst":
        data = zstandard.ZstdDecompressor().stream_reader(io.BytesIO(data)).read()
    return json.loads(data)


def differences(a, b, path="", out=None):
    """Every leaf that differs: (path without indexes, full path, python, rust)."""
    out = [] if out is None else out
    if isinstance(a, dict) and isinstance(b, dict):
        for key in a.keys() | b.keys():
            if key not in RANDOM:
                differences(a.get(key, "<absent>"), b.get(key, "<absent>"), f"{path}.{key}", out)
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            out.append((re.sub(r"\[\d+\]", "[]", path) + " (length)", path, len(a), len(b)))
        for index, (x, y) in enumerate(zip(a, b)):
            differences(x, y, f"{path}[{index}]", out)
    elif a != b:
        out.append((re.sub(r"\[\d+\]", "[]", path), path, a, b))
    return out


def count(value):
    if isinstance(value, dict):
        return sum(count(v) for v in value.values())
    if isinstance(value, list):
        return sum(count(v) for v in value)
    return 1


def keys(texts):
    return [hashlib.sha1(text.strip().encode()).hexdigest()[:16] for text in texts]


def sent(python, rust):
    """The texts given to the translator, in the order of the document where both know it."""
    tracking = json.loads(next(python.glob("work/*/translate_tracking.json")).read_text())
    a = [p["input"] for part in tracking.values() for group in part for p in group["paragraph"] if p.get("input")]
    b = [p["input"] for p in json.loads((rust / "tracking.json").read_text())]
    return keys(a), keys(b), dict(zip(keys(a) + keys(b), a + b))


def main(python, rust):
    for stage in STAGES:
        a = load(next(python.glob(f"stages/*/part-0000/{stage}.json.zst")))
        b = load(rust / f"{stage}.json")
        found = differences(a, b)
        count_of = lambda doc: sum(len(page.get("paragraphs", [])) for page in doc["pages"])
        print(f"{stage}: {count(a)} values, {len(found)} differ; paragraphs {count_of(a)} / {count_of(b)}")
        kinds = collections.defaultdict(list)
        for kind, full, x, y in found:
            kinds[kind].append((full, x, y))
        for kind, items in sorted(kinds.items(), key=lambda item: -len(item[1]))[:12]:
            numbers = [abs(x - y) for _, x, y in items if all(type(v) in (int, float) for v in (x, y))]
            full, x, y = items[0]
            largest = f", largest {max(numbers):.6g}" if numbers else ""
            print(f"    {len(items):6} {kind}{largest}; first {full}: {str(x)[:60]} / {str(y)[:60]}")
    a, b, texts = sent(python, rust)
    only_a, only_b = collections.Counter(a) - collections.Counter(b), collections.Counter(b) - collections.Counter(a)
    print(f"source_key: {len(a)} / {len(b)}; only Python {sum(only_a.values())}, only Rust {sum(only_b.values())}")
    for name, only in (("Python", only_a), ("Rust", only_b)):
        for key in list(only)[:10]:
            print(f"    only {name} {key} {texts[key][:100]!r}")


main(Path(sys.argv[1]), Path(sys.argv[2]))
