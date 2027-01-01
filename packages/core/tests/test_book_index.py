"""Test the whole-book index (`book_index.py`) with a fake embedding (no model download, no network).

  uv run pytest -q packages/core/tests/test_book_index.py
  uv run pytest -q packages/core/tests/test_book_index.py -m "not slow"   # skip the append/rebuild run through the pipeline

A five-page PDF is built with raw content streams, so the PDF-space position of every paragraph is known: a plain page, a page rotated
90 degrees with a CropBox away from the origin, a translated scanned page (no text layer, source text only in paragraphs.json), an
untranslated scanned page, and an untranslated text page. Checks: chunk boxes match parmap's normalization; hits join the right
paragraph on the rotated and cropped pages; the scanned page is searchable through its OCR text and a newly translated scanned page is
added without re-embedding the rest; cancel stops after at most one batch and leaves the previous index current with no `.tmp-*`;
leftovers of a killed writer are cleaned; vectors load without pickle; concurrent questions share one build; the index survives an
append and a rebuild of the translation.
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import os
import subprocess
import threading
import time
from pathlib import Path

import numpy as np
import pikepdf
import pymupdf
import pytest

from support.books import synthetic_book
from support.fake_embedder import FakeEmbedder
from support.paths import CLI, CORE
from twinlex import book_index as bi, parmap
from twinlex.pages import covered

BASE = {
    "p1a": "The rate limiter uses a token bucket refilled every second so bursts are absorbed while the average request rate stays bounded",
    "p1b": "Garbage collection pauses grow with the heap size so the service keeps young generations small and tunes the survivor ratio",
    "p2a": "Rotated page about consistent hashing where each node owns several virtual points on the ring to spread keys evenly",
    "p2b": "Rotated page about write ahead logging where every change is appended before the data pages are flushed to disk",
    "p3": "Scanned page about bloom filters that answer membership queries with false positives but never false negatives at all",
    "p4": "Untranslated scanned page about quorum reads which only an OCR pass could ever reveal to the index",
    "p5": "Untranslated text page about circuit breakers that open after repeated failures and probe the dependency again later",
}
TOPICS = {key: f"{text}. {text}." for key, text in BASE.items()}  # longer than MIN_CHARS: one chunk per paragraph


def lines(text: str, width: int = 48) -> list[str]:
    out, line = [], ""
    for word in text.split():
        if line and len(line) + len(word) + 1 > width:
            out.append(line)
            line = word
        else:
            line = f"{line} {word}".strip()
    return [*out, line]


def stream(blocks: list[tuple[float, float, str]]) -> bytes:
    """Text blocks at PDF user-space (x, first baseline y), 9 pt Helvetica, 11 pt leading."""
    parts = []
    for x, y, text in blocks:
        body = " Tj T* ".join(f"({line})" for line in lines(text))
        parts.append(f"BT /F1 9 Tf 11 TL {x} {y} Td {body} Tj ET")
    return "\n".join(parts).encode()


def pdf_box(x: float, y: float, text: str) -> dict:
    """Approximate PDF-space box of a block written by `stream` (ascent above the first baseline, descent below the last)."""
    n = len(lines(text))
    width = max(pymupdf.get_text_length(line, "helv", 9) for line in lines(text))
    return {"x": x, "y": y - 11 * (n - 1) - 3, "x2": x + width, "y2": y + 9}


CROP = {"x": 50, "y": 60, "x2": 550, "y2": 760}
LAYOUT = {
    1: dict(crop={"x": 0, "y": 0, "x2": 600, "y2": 800}, rotate=0, blocks=[(60, 720, "p1a"), (60, 420, "p1b")]),
    2: dict(crop=CROP, rotate=90, blocks=[(100, 700, "p2a"), (100, 300, "p2b")]),
    3: dict(crop={"x": 0, "y": 0, "x2": 600, "y2": 800}, rotate=0, blocks=[]),
    4: dict(crop={"x": 0, "y": 0, "x2": 600, "y2": 800}, rotate=0, blocks=[]),
    5: dict(crop={"x": 0, "y": 0, "x2": 600, "y2": 800}, rotate=0, blocks=[(60, 700, "p5")]),
}
SCAN_BOX = [0.1, 0.1, 0.9, 0.3]


def make_book(folder: Path, translated: str = "1-3", rev: int = 1) -> tuple[Path, Path]:
    """(PDF, out_dir) of the five-page book, with result.json and paragraphs.json for the translated pages."""
    folder.mkdir(parents=True, exist_ok=True)
    pdf_path = folder / "book.pdf"
    pdf = pikepdf.new()
    font = pdf.make_indirect(pikepdf.Dictionary(Type=pikepdf.Name.Font, Subtype=pikepdf.Name.Type1, BaseFont=pikepdf.Name.Helvetica))
    for number in sorted(LAYOUT):
        spec = LAYOUT[number]
        c = spec["crop"]
        content = stream([(x, y, TOPICS[key]) for x, y, key in spec["blocks"]])
        page = pikepdf.Dictionary(
            Type=pikepdf.Name.Page,
            MediaBox=[0, 0, 600, 800],
            CropBox=[c["x"], c["y"], c["x2"], c["y2"]],
            Rotate=spec["rotate"],
            Resources=pikepdf.Dictionary(Font=pikepdf.Dictionary(F1=font)),
            Contents=pdf.make_stream(content),
        )
        pdf.pages.append(pikepdf.Page(page))
    pdf.save(pdf_path)
    out_dir = folder / "book-vi"
    out_dir.mkdir(exist_ok=True)
    write_translation(out_dir, pdf_path, translated, rev)
    return pdf_path, out_dir


def write_translation(out_dir: Path, pdf_path: Path, translated: str, rev: int) -> None:
    pages = {i + 1 for i in covered(translated, 5)}
    paragraphs = []
    for number in sorted(pages):
        spec = LAYOUT[number]
        for index, (x, y, key) in enumerate(spec["blocks"], 1):
            text = TOPICS[key]
            paragraphs.append(
                {
                    "id": parmap.paragraph_id(number, index, text),
                    "page": number,
                    "kind": "body",
                    "src_box": parmap.normalize_box(pdf_box(x, y, text), spec["crop"]),
                    "src_text": text,
                    "dst_text": f"[VI] {key}",
                }
            )
        if number in (3, 4):  # scanned: only the OCR source text in the map
            key = f"p{number}"
            paragraphs.append(
                {
                    "id": parmap.paragraph_id(number, 1, TOPICS[key]),
                    "page": number,
                    "kind": "body",
                    "src_box": SCAN_BOX,
                    "src_text": TOPICS[key],
                    "dst_text": f"[VI] {key}",
                }
            )
    (out_dir / parmap.FILE_NAME).write_text(json.dumps({"version": 1, "book_rev": rev, "paragraphs": paragraphs}), encoding="utf-8")
    sha = hashlib.sha256(pdf_path.read_bytes()).hexdigest()
    result = {"status": "ok", "pages": translated, "total_pages": 5, "book_rev": rev, "source_sha256": sha}
    (out_dir / "result.json").write_text(json.dumps(result), encoding="utf-8")


def para_id(out_dir: Path, page: int, key: str) -> str:
    return next(p["id"] for p in parmap.read_map(out_dir)["paragraphs"] if p["page"] == page and p["src_text"] == TOPICS[key])


def leftovers(out_dir: Path) -> list[str]:
    return sorted(p.name for p in (out_dir / bi.DIR_NAME).iterdir() if p.name.startswith(".tmp-"))


def pointer(out_dir: Path) -> str:
    return json.loads((out_dir / bi.DIR_NAME / bi.POINTER).read_text(encoding="utf-8"))["dir"]


# ---------- chunking and coordinates


def test_chunks_follow_parmap_frame(tmp_path):
    pdf, out = make_book(tmp_path)
    chunks, skipped, pages = bi.extract_chunks(pdf, bi.book_state(out))
    assert pages == 5 and skipped == [4]
    by_text = {c.text: c for c in chunks}
    for number in (1, 2, 5):
        spec = LAYOUT[number]
        for x, y, key in spec["blocks"]:
            chunk = by_text[TOPICS[key]]
            assert chunk.page == number and chunk.source == "pdf"
            want = parmap.normalize_box(pdf_box(x, y, TOPICS[key]), spec["crop"])
            assert np.allclose(chunk.box, want, atol=0.01), (key, chunk.box, want)
    scan = by_text[TOPICS["p3"]]
    assert scan.source == "ocr" and scan.page == 3 and list(scan.box) == SCAN_BOX
    assert TOPICS["p4"] not in by_text


def test_page_chunks_merge_and_cut():
    short = [("alpha " * 10, [0.1, 0.1, 0.2, 0.2]), ("beta " * 40, [0.3, 0.3, 0.4, 0.4])]
    merged = bi.page_chunks(7, short, "pdf")
    assert len(merged) == 1 and merged[0].box == (0.1, 0.1, 0.4, 0.4) and merged[0].id == "c7-1"
    long_text = " ".join(f"Sentence number {i} is here." for i in range(200))
    cut = bi.page_chunks(1, [(long_text, [0, 0, 1, 1])], "pdf")
    assert len(cut) > 1 and all(len(c.text) <= bi.MAX_CHARS for c in cut) and all(c.text.endswith(".") for c in cut[:-1])
    assert " ".join(c.text for c in cut) == long_text


def test_words():
    assert bi.words("Rate Limiters, tokens and APIs") == ["rate", "limiter", "token", "and", "api"]
    assert bi.words("レート 制限") == ["レー", "ート", "ト制", "制限"]


# ---------- build, search, attach


def test_search_and_attach(tmp_path):
    pdf, out = make_book(tmp_path)
    emb = FakeEmbedder()
    index = bi.build(pdf, out, emb)
    assert index.meta["skipped_pages"] == [4] and index.meta["ocr_pages"] == [3] and index.meta["book_rev"] == 1
    assert index.meta["source_sha256"] == hashlib.sha256(pdf.read_bytes()).hexdigest()

    cases = [("p2b", 2, True), ("p2a", 2, True), ("p1a", 1, True), ("p3", 3, True), ("p5", 5, False)]
    for key, page, translated in cases:
        result = index.search(TOPICS[key], ["extra"], k=3)
        top = result.hits[0]
        assert top.chunk.page == page and top.chunk.text == TOPICS[key], key
        assert not result.below_threshold and result.top_cosine > 0.99
        attached = bi.attach_paragraphs(result.hits[:1], out)[0]
        assert attached.translated is translated
        assert attached.paragraph_id == (para_id(out, page, key) if translated else None), key
        assert attached.dst_text == (f"[VI] {key}" if translated else None)

    vague = index.search("zebra xylophone", k=8)
    assert vague.below_threshold and len(vague.hits) == len(index.chunks)  # never empty: the flag is only advice
    per_page = index.search("page", k=8, per_page=1)
    assert len({h.chunk.page for h in per_page.hits}) == len(per_page.hits)
    with pytest.raises(bi.BookIndexError):
        index.search("  ")


def test_keywords_steer_lexical_rank(tmp_path):
    pdf, out = make_book(tmp_path)
    index = bi.build(pdf, out, FakeEmbedder())
    result = index.search("which page explains it", ["bloom", "filters", "membership"], k=2)
    assert result.hits[0].chunk.page == 3


def test_load_roundtrip_and_rejects(tmp_path):
    pdf, out = make_book(tmp_path)
    emb = FakeEmbedder()
    built = bi.build(pdf, out, emb)
    loaded = bi.load(out, emb)
    assert loaded is not None and loaded.chunks == built.chunks and loaded.vectors.dtype == np.float32
    assert np.allclose(loaded.vectors, built.vectors, atol=1e-3)
    folder = out / bi.DIR_NAME / pointer(out)
    assert np.load(folder / "vectors.npy", allow_pickle=False).dtype == np.float16

    other = FakeEmbedder()
    other.model_id = "another-model"
    assert bi.load(out, other) is None

    meta = json.loads((folder / "meta.json").read_text(encoding="utf-8"))
    (folder / "meta.json").write_text(json.dumps({**meta, "format_version": 99}), encoding="utf-8")
    assert bi.load(out, emb) is None
    (folder / "meta.json").write_text(json.dumps(meta), encoding="utf-8")

    np.save(folder / "vectors.npy", np.array([{"x": 1}] * len(built.chunks), dtype=object), allow_pickle=True)
    assert bi.load(out, emb) is None  # a pickled array is refused, not executed

    (out / bi.DIR_NAME / bi.POINTER).write_text(json.dumps({"format_version": 1, "dir": "../.."}), encoding="utf-8")
    assert bi.load(out, emb) is None


def test_errors(tmp_path):
    pdf, out = make_book(tmp_path)
    with pytest.raises(bi.BookIndexError, match="Không mở được file PDF gốc"):
        bi.build(tmp_path / "missing.pdf", out, FakeEmbedder())
    broken = tmp_path / "broken.pdf"
    broken.write_bytes(b"not a pdf")
    with pytest.raises(bi.BookIndexError, match="Không mở được file PDF gốc"):
        bi.build(broken, out, FakeEmbedder())

    scan_pdf = pikepdf.new()
    for _ in range(2):
        scan_pdf.add_blank_page()
    scan_path = tmp_path / "scan.pdf"
    scan_pdf.save(scan_path)
    scan_out = tmp_path / "scan-vi"
    scan_out.mkdir()
    with pytest.raises(bi.BookIndexError, match="sách scan"):
        bi.build(scan_path, scan_out, FakeEmbedder())


def test_source_sha256_order(tmp_path, monkeypatch):
    pdf, out = make_book(tmp_path)
    real = hashlib.sha256(pdf.read_bytes()).hexdigest()
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    result["source_sha256"] = "a" * 64
    (out / "result.json").write_text(json.dumps(result), encoding="utf-8")
    assert bi.source_sha256(pdf, out) == "a" * 64

    del result["source_sha256"]
    (out / "result.json").write_text(json.dumps(result), encoding="utf-8")
    (out / "book.glossary.report.json").write_text(json.dumps({"fingerprint": {"pdf_sha256": "b" * 64}}), encoding="utf-8")
    assert bi.source_sha256(pdf, out) == "b" * 64

    (out / "book.glossary.report.json").unlink()
    assert bi.source_sha256(pdf, out) == real
    monkeypatch.setattr(hashlib, "file_digest", lambda *a, **k: pytest.fail("hashed again"))
    assert bi.source_sha256(pdf, out) == real  # cached by path, mtime and size


# ---------- append, cancel, leftovers


def test_extend_adds_newly_translated_scan_pages(tmp_path):
    pdf, out = make_book(tmp_path, translated="1-2", rev=1)
    emb = FakeEmbedder()
    first = bi.ensure(pdf, out, emb)
    assert first.meta["skipped_pages"] == [3, 4] and all(c.page != 3 for c in first.chunks)
    assert bi.ensure(pdf, out, emb) is not first and emb.embedded == len(first.chunks)  # loaded again, nothing embedded

    write_translation(out, pdf, "1-3", rev=2)
    before = emb.embedded
    second = bi.ensure(tmp_path / "gone.pdf", out, emb)  # extending needs no PDF
    assert emb.embedded - before == 1  # only the newly translated scanned page
    assert second.meta["book_rev"] == 2 and second.meta["skipped_pages"] == [4] and second.meta["ocr_pages"] == [3]
    assert [c.page for c in second.chunks] == sorted(c.page for c in second.chunks)
    assert second.search(TOPICS["p3"], k=1).hits[0].chunk.page == 3
    loaded = bi.load(out, emb)
    assert loaded is not None and len(loaded.chunks) == len(first.chunks) + 1
    assert len([p for p in (out / bi.DIR_NAME).iterdir() if p.is_dir()]) == 1


def test_cancel_keeps_previous_index(tmp_path, monkeypatch):
    monkeypatch.setattr(bi, "BATCH", 2)
    pdf, out = make_book(tmp_path)
    bi.build(pdf, out, FakeEmbedder())
    old = pointer(out)
    cancel = threading.Event()
    emb = FakeEmbedder(on_batch=lambda n: cancel.set())
    with pytest.raises(bi.Cancelled):
        bi.build(pdf, out, emb, cancel=cancel)
    assert len(emb.batches) == 1  # stopped before the next batch
    assert pointer(out) == old and leftovers(out) == []
    assert bi.load(out, FakeEmbedder()) is not None


def test_leftovers_of_a_killed_writer_are_cleaned(tmp_path):
    pdf, out = make_book(tmp_path)
    bi.build(pdf, out, FakeEmbedder())
    old = pointer(out)
    dead = out / bi.DIR_NAME / ".tmp-deadbeef"
    dead.mkdir()
    (dead / "vectors.npy").write_bytes(b"half written")
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    (out / "result.json").write_text(json.dumps({**result, "book_rev": 2}), encoding="utf-8")
    bi.ensure(pdf, out, FakeEmbedder())
    assert leftovers(out) == [] and pointer(out) != old
    assert [p.name for p in (out / bi.DIR_NAME).iterdir() if p.is_dir()] == [pointer(out)]


# ---------- per-process cache


class Gate:
    """Blocks the fake embedder inside batch `at` until released."""

    def __init__(self, at: int = 1):
        self.at, self.inside, self.release = at, threading.Event(), threading.Event()

    def __call__(self, n: int) -> None:
        if n == self.at:
            self.inside.set()
            assert self.release.wait(10)


async def until(pred, timeout: float = 5.0) -> None:
    end = time.monotonic() + timeout
    while not pred():
        assert time.monotonic() < end, "condition not reached"
        await asyncio.sleep(0.01)


def test_cache_shares_one_build(tmp_path):
    pdf, out = make_book(tmp_path)
    gate = Gate()
    emb = FakeEmbedder(on_batch=gate)
    made = []

    def factory(progress, cancel):
        made.append(1)
        return emb

    async def scenario():
        cache = bi.BookIndexes(factory)
        seen: list[tuple] = []
        first = asyncio.create_task(cache.get(pdf, out, lambda *a: seen.append(a)))
        second = asyncio.create_task(cache.get(pdf, out))
        await asyncio.to_thread(gate.inside.wait, 5)
        gate.release.set()
        a, b = await asyncio.gather(first, second)
        assert a is b and len(made) == 1
        assert ("index", len(a.chunks), len(a.chunks)) in seen
        batches = len(emb.batches)
        assert await cache.get(pdf, out) is a and len(emb.batches) == batches  # cached: no thread, no reload

        write_translation(out, pdf, "1-4", rev=2)  # an append: the next question sees it
        c = await cache.get(pdf, out)
        assert c is not a and c.meta["book_rev"] == 2 and 4 in c.meta["ocr_pages"]

    asyncio.run(scenario())


def test_cache_cancel_waits_for_thread(tmp_path, monkeypatch):
    monkeypatch.setattr(bi, "BATCH", 2)
    monkeypatch.setattr(bi, "HEARTBEAT_S", 0.02)
    pdf, out = make_book(tmp_path)
    gate = Gate()
    emb = FakeEmbedder(on_batch=gate)

    async def scenario():
        cache = bi.BookIndexes(lambda progress, cancel: emb)
        beats: list[tuple] = []
        one = asyncio.create_task(cache.get(pdf, out, lambda *a: beats.append(a)))
        two = asyncio.create_task(cache.get(pdf, out))
        await asyncio.to_thread(gate.inside.wait, 5)
        await until(lambda: len(beats) >= 3)  # heartbeats while the batch is stuck
        assert beats[0] == ("start", 0, 0)

        key = str(out.resolve())
        job = cache._jobs[key]
        one.cancel()
        await until(lambda: one.done())
        assert job.waiters == 1 and not job.cancel.is_set()  # another question still waits
        two.cancel()
        await until(lambda: two.done())
        assert job.cancel.is_set() and cache._jobs.get(key) is job  # still held: the thread has not returned

        third = asyncio.create_task(cache.get(pdf, out))
        await asyncio.sleep(0.05)
        assert not third.done() and len(emb.batches) == 1
        emb.on_batch = None
        gate.release.set()
        index = await third
        assert len(emb.batches) == 1 + -(-len(index.chunks) // 2)  # the cancelled run stopped after its batch, the new one ran in full
        assert leftovers(out) == []

    asyncio.run(scenario())


def test_cache_timeout_cancels_run(tmp_path, monkeypatch):
    monkeypatch.setattr(bi, "BATCH", 2)
    pdf, out = make_book(tmp_path)
    gate = Gate()
    emb = FakeEmbedder(on_batch=gate)

    async def scenario():
        cache = bi.BookIndexes(lambda progress, cancel: emb)
        with pytest.raises(TimeoutError):
            await cache.get(pdf, out, timeout=0.2)
        job = cache._jobs[str(out.resolve())]
        assert job.cancel.is_set()
        gate.release.set()
        await asyncio.wait({job.task})
        with pytest.raises(bi.Cancelled):
            job.task.result()
        assert not (out / bi.DIR_NAME / bi.POINTER).exists()

    asyncio.run(scenario())


def test_cache_reports_errors(tmp_path):
    _, out = make_book(tmp_path)

    async def scenario():
        cache = bi.BookIndexes(lambda progress, cancel: FakeEmbedder())
        with pytest.raises(bi.BookIndexError, match="Không mở được file PDF gốc"):
            await cache.get(tmp_path / "missing.pdf", out)
        assert not cache._jobs

    asyncio.run(scenario())


# ---------- the index folder survives an append and a rebuild


def translate(stub_url: str, pdf: Path, out: Path, *extra: str) -> subprocess.CompletedProcess:
    cmd = [*CLI, "translate", str(pdf), "--out", str(out), "--no-review", "--model", "openai/stub"]
    cmd += ["--api-base", stub_url, "--env-file", os.devnull, "--no-toc", *extra]
    return subprocess.run(cmd, capture_output=True, text=True, env={**os.environ, "OPENAI_API_KEY": "stub"}, cwd=CORE)


@pytest.mark.slow
def test_index_survives_append_and_rebuild(stub_llm, tmp_path):
    book = synthetic_book(tmp_path)
    stub = stub_llm()
    out = tmp_path / "book-vi"
    proc = translate(stub.url, book.pdf, out, "--pages", "1-2")
    assert proc.returncode == 0, proc.stderr[-2000:]
    emb = FakeEmbedder()
    first = bi.ensure(book.pdf, out, emb)
    assert first.meta["book_rev"] == bi.book_state(out).book_rev

    proc = translate(stub.url, book.pdf, out, "--append", "--pages", "3-4")
    assert proc.returncode == 0, proc.stderr[-2000:]
    assert bi.load(out, emb) is not None  # the append swapped files only
    state = bi.book_state(out)
    assert state.translated == frozenset({1, 2, 3, 4})
    second = bi.ensure(book.pdf, out, emb)
    assert second.meta["book_rev"] == state.book_rev != first.meta["book_rev"]
    hit = second.search(first.chunks[0].text, k=1).hits[0]
    assert bi.attach_paragraphs([hit], out)[0].translated

    proc = translate(stub.url, book.pdf, out, "--rebuild")
    assert proc.returncode == 0, proc.stderr[-2000:]
    loaded = bi.load(out, emb)
    assert loaded is not None and loaded.meta["book_rev"] == second.meta["book_rev"]
