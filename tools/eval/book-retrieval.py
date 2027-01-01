#!/usr/bin/env python3
"""Measure how often whole-book search finds the right page, through the reading assistant's own search path.

Builds (or reuses) the book's index with the real embedding model (`twinlex.book_index`), answers each question of a JSONL set
(`{"q", "pages", "split", "prev"?}`) with `twinlex.assist.search_passages` (the excerpts a whole-book question sends to the LLM:
k = TOP_K, at most PER_PAGE per page, only LOW_MATCH_K below the threshold) and reports, for the chosen split, the share of answerable
questions whose gold page is among those excerpts, plus how the "uncertain" threshold splits answerable and unanswerable ones.

    uv run python tools/eval/book-retrieval.py BOOK.pdf QUESTIONS.jsonl --queries QUERIES.jsonl --split test
    uv run python tools/eval/book-retrieval.py ... --engine rust      # the same through the Rust engine (packages/engine/examples/book_search.rs)

`--queries` (`{"id", "query", "keywords"}`, the question rewritten by an LLM in the book's language, `id` = line number
in QUESTIONS) stands for the assistant's rewrite call; without it the query is what the assistant uses when that call fails: the raw
question joined to `prev`, no keywords. `--model-dir` holds model-int8.onnx and tokenizer.json (default: the core's download cache;
files are checked against the sizes and sha256 written in embed_model.py). Question sets are built by a separate agent from the book
text and live in the gitignored `samples/book-qa/`.
"""

from __future__ import annotations

import argparse
import dataclasses
import json
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from twinlex import assist, book_index, downloads, embed_model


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


def search_python(args: argparse.Namespace, out_dir: Path, queries: list[tuple[str, list[str]]]) -> tuple[int, float, list[Found]]:
    """(chunks of the index, seconds to get it, what each query found) through the Python core."""
    folder = args.model_dir or embed_model.ensure_files()
    if args.model_dir and (broken := downloads.missing(dataclasses.replace(embed_model.package(), folder=lambda: folder))):
        sys.exit(f"{folder}: {', '.join(f.name for f in broken)} not as recorded in embed_model.py")
    embedder = embed_model.E5Embedder(folder, args.threads)
    t0 = time.perf_counter()
    index = book_index.ensure(args.pdf, out_dir, embedder)
    index_s = time.perf_counter() - t0
    found = []
    for query, keywords in queries:
        t0 = time.perf_counter()
        s = assist.search_passages(index, out_dir, query, keywords)
        ms = (time.perf_counter() - t0) * 1000
        found.append(Found([a.hit.chunk.page for a in s.passages], s.top_cosine, s.below_threshold, ms))
    return len(index.chunks), index_s, found


def search_rust(args: argparse.Namespace, out_dir: Path, queries: list[tuple[str, list[str]]]) -> tuple[int, float, list[Found]]:
    """The same through the Rust engine, with the model of the download cache."""
    if args.model_dir or args.threads:
        sys.exit("--model-dir and --threads are for --engine python")
    engine = Path(__file__).resolve().parents[2] / "packages" / "engine"
    command = [shutil.which("cargo") or "cargo", "run", "--release", "--quiet", "--example", "book_search", "--", args.pdf.resolve(), out_dir.resolve()]
    asked = "".join(json.dumps({"query": query, "keywords": keywords}) + "\n" for query, keywords in queries)
    done = subprocess.run(command, cwd=engine, input=asked, stdout=subprocess.PIPE, encoding="utf-8", check=True)
    about, *rows = map(json.loads, done.stdout.splitlines())
    return about["chunks"], about["index_s"], [Found(**row) for row in rows]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("pdf", type=Path)
    ap.add_argument("questions", type=Path)
    ap.add_argument("--queries", type=Path, help="JSONL {id, query, keywords}: questions rewritten in the book's language")
    ap.add_argument("--model-dir", type=Path, help="folder with model-int8.onnx and tokenizer.json")
    ap.add_argument("--index-dir", type=Path, help="translation folder to keep the index in (reused when present); default: temporary")
    ap.add_argument("--engine", choices=["python", "rust"], default="python")
    ap.add_argument("--split", default="test", help="tune | test | all")
    ap.add_argument("--threads", type=int, default=None)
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
        return assist.fallback_query(r["q"], r.get("prev")), []

    search = search_rust if args.engine == "rust" else search_python
    chunks, index_s, answers = search(args, out_dir, [query_of(r) for r in rows])
    query_ms = statistics.mean(answer.ms for answer in answers) if answers else 0.0
    print(f"engine={args.engine} chunks={chunks} index_s={index_s:.1f} index_dir={out_dir}")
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
    print(f"split={args.split} k={book_index.TOP_K} per_page={book_index.PER_PAGE} recall={hit}/{len(asked)}={rate:.1%}")
    for q, gold, got in misses:
        print(f"   MISS {q!r} gold={gold} got={got}")
    result: dict = {"engine": args.engine, "chunks": chunks, "index_s": index_s, "query_ms": query_ms, "hit": hit, "asked": len(asked), "misses": misses}

    if asked:
        pos = [found[r["idx"]].top_cosine for r in asked]
        below = sum(found[r["idx"]].below_threshold for r in asked)
        print(f"top-1 cosine answerable: median={statistics.median(pos):.3f} min={min(pos):.3f}; {below}/{len(asked)} below threshold")
    if unanswerable:
        neg = [found[r["idx"]].top_cosine for r in unanswerable]
        below = sum(found[r["idx"]].below_threshold for r in unanswerable)
        print(f"top-1 cosine unanswerable: median={statistics.median(neg):.3f} max={max(neg):.3f}; {below}/{len(neg)} below threshold")
    print(f"query_ms={query_ms:.1f} threshold={book_index.THRESHOLD}")
    if args.json:
        args.json.write_text(json.dumps(result, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
