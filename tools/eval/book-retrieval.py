#!/usr/bin/env python3
"""Measure how often whole-book search finds the right page, through the reading assistant's own search path.

Builds (or reuses) the book's index with the real embedding model through the Rust engine
(packages/engine/examples/book_search.rs), searches it for each question of a JSONL set (`{"q", "pages", "split", "prev"?}`) as a
whole-book question does (the excerpts that are sent to the LLM) and reports, for the chosen split, the share of answerable
questions whose gold page is among those excerpts, plus how the "uncertain" threshold splits answerable and unanswerable ones.

    uv run --project tools/eval python tools/eval/book-retrieval.py BOOK.pdf QUESTIONS.jsonl --queries QUERIES.jsonl --split test

`--queries` (`{"id", "query", "keywords"}`, the question rewritten by an LLM in the book's language, `id` = line number
in QUESTIONS) stands for the assistant's rewrite call; without it the query is what the assistant uses when that call fails: the raw
question joined to `prev`, no keywords. Question sets are built by a separate agent from the book
text and live in the gitignored `samples/book-qa/`.
"""

from __future__ import annotations

import argparse
import dataclasses
import json
import statistics
import sys
import tempfile
import time
from pathlib import Path

from engine import run_example


def load_questions(path: Path, split: str) -> list[dict]:
    rows = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]
    for i, r in enumerate(rows):
        r["idx"] = i
    return [r for r in rows if split == "all" or r.get("split") == split]


def load_queries(path: Path | None) -> dict[int, dict]:
    if not path:
        return {}
    return {r["id"]: r for r in map(json.loads, path.read_text(encoding="utf-8").splitlines()) if r}


@dataclasses.dataclass
class Found:
    """What one question found: the pages of its excerpts, the best cosine, whether that is below the threshold, and the time it took."""

    pages: list[int]
    top_cosine: float
    below_threshold: bool
    ms: float


def search(args: argparse.Namespace, out_dir: Path, queries: list[tuple[str, list[str]]]) -> tuple[dict, list[Found]]:
    """What the example says about the index and the search, and what each query found."""
    rows = [{"query": query, "keywords": keywords} for query, keywords in queries]
    about, *found = run_example("book_search", [args.pdf.resolve(), out_dir.resolve()], rows)
    return about, [Found(**row) for row in found]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("pdf", type=Path)
    ap.add_argument("questions", type=Path)
    ap.add_argument("--queries", type=Path, help="JSONL {id, query, keywords}: questions rewritten in the book's language")
    ap.add_argument("--index-dir", type=Path, help="translation folder to keep the index in (reused when present); default: temporary")
    ap.add_argument("--split", default="test", help="tune | test | all")
    ap.add_argument("--json", type=Path, help="write the full result here")
    args = ap.parse_args()

    out_dir = args.index_dir or Path(tempfile.mkdtemp(prefix="book-retrieval."))
    out_dir.mkdir(parents=True, exist_ok=True)

    rows = load_questions(args.questions, args.split)
    rewritten = load_queries(args.queries)

    def query_of(r: dict) -> tuple[str, list[str]]:
        if r["idx"] in rewritten:
            q = rewritten[r["idx"]]
            return q["query"], list(q.get("keywords") or [])
        return " ".join(filter(None, [r.get("prev"), r["q"]])), []

    about, answers = search(args, out_dir, [query_of(r) for r in rows])
    query_ms = statistics.mean(answer.ms for answer in answers) if answers else 0.0
    print(f"chunks={about['chunks']} index_s={about['index_s']:.1f} index_dir={out_dir}")
    found = {r["idx"]: answer for r, answer in zip(rows, answers, strict=True)}
    asked = [r for r in rows if r["pages"]]
    unanswerable = [r for r in rows if not r["pages"]]

    hit, misses = 0, []
    for r in asked:
        got = found[r["idx"]].pages
        if any(p in r["pages"] for p in got):
            hit += 1
        else:
            misses.append((r["q"], r["pages"], got))
    rate = hit / len(asked) if asked else float("nan")
    print(f"split={args.split} k={about['k']} per_page={about['per_page']} recall={hit}/{len(asked)}={rate:.1%}")
    for q, gold, got in misses:
        print(f"   MISS {q!r} gold={gold} got={got}")
    result: dict = {"chunks": about["chunks"], "index_s": about["index_s"], "query_ms": query_ms, "hit": hit, "asked": len(asked), "misses": misses}

    if asked:
        pos = [found[r["idx"]].top_cosine for r in asked]
        below = sum(found[r["idx"]].below_threshold for r in asked)
        print(f"top-1 cosine answerable: median={statistics.median(pos):.3f} min={min(pos):.3f}; {below}/{len(asked)} below threshold")
    if unanswerable:
        neg = [found[r["idx"]].top_cosine for r in unanswerable]
        below = sum(found[r["idx"]].below_threshold for r in unanswerable)
        print(f"top-1 cosine unanswerable: median={statistics.median(neg):.3f} max={max(neg):.3f}; {below}/{len(neg)} below threshold")
    print(f"query_ms={query_ms:.1f} threshold={about['threshold']:.3f}")
    if args.json:
        args.json.write_text(json.dumps(result, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
