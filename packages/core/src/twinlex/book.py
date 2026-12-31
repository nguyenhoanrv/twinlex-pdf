"""A book translated piece by piece: `translate --append` translates some more pages and splices them into the whole book's translation.

A book is one result directory (`out_dir`) holding the translation of part of its pages; each append adds another part. An append
runs the existing pipeline on the new pages in a temporary directory next to `out_dir`, splices the new pages into the whole book's
PDF (`splice.py`), merges the paragraph map, the translation memory and the glossary, then swaps the files in atomically, the same
way `--rebuild` does. If it fails or is cancelled midway, every file of the book stays intact.

The book's `result.json` gains (see docs/translation-runs.md, section "Long books translated in parts"):
  pages          normalised spec of every translated page ("1-4", never "1-2,3-4"); null means the whole book
  segments       [{pages, model, finished_at, translate_s, setup_s, glossary_usd, translate_usd}] one entry per part
  source_sha256  sha256 of the original PDF, so a later append can check it is the same book
  book_rev       incremented on every commit; also stored in paragraphs.json to tell that both files belong to the same commit
"""

from __future__ import annotations

import dataclasses
import json
import os
import shutil
import time
import uuid
from datetime import datetime
from pathlib import Path
from typing import TYPE_CHECKING, TypeGuard

from . import edits, parmap, splice
from .contracts_io import RunResult, dump_result, result_data
from .events import cancel_deferred
from .glossary import merge_book_reports, norm, sha256_of
from .memory import TranslationMemory, atomic_write_text
from .pages import canonical, covered, parse_pages, to_spec

if TYPE_CHECKING:
    from .config import Settings
    from .events import Progress
    from .pipeline import TranslateOptions

MEMORY_FILE = "translations.json"
MEMORY_TMP = ".translations.new.json"
CACHE_FILE = "imagepage-cache.json"
REVIEW_FILE = "review.jsonl"
KEEP = {edits.OVERRIDES_FILE, edits.USER_GLOSSARY_FILE, "notes.json", "chat.json"}  # app-owned files: append and rebuild never touch them
SEED = [MEMORY_FILE, edits.OVERRIDES_FILE, edits.USER_GLOSSARY_FILE, edits.APPLIED_FILE]
NOT_COMMITTED = KEEP | {
    edits.APPLIED_FILE,
    "run.log",
    "result.json",
    "last-run.json",
    MEMORY_TMP,
}  # everything else in the temporary directory is swapped into out_dir
NOT_COMMITTED_REBUILD = NOT_COMMITTED - {edits.APPLIED_FILE}  # only a rebuild records glossary edits as applied
FIRST_RUN_KEYS = (
    "model",
    "review_model",
    "glossary_report",
    "glossary_usage",
    "usage",
    "cost_usd",
    "billing",
    "elapsed_s",
    "finished_at",
    "proxy_stats",
    "timing",
)
RETRANSLATE_HINT = (
    "hãy dịch lại cả phần đã có (hộp thoại Dịch của app làm vậy với bản dịch này) để có bộ nhớ dịch và bản đồ đoạn rồi dịch thêm"
)


class BookError(RuntimeError):
    """An append rejected before it runs; the message is meant for the user."""


def result_ok(result: dict | None) -> TypeGuard[dict]:
    """result.json of a successful run in the current format: it has `status` "ok" and `finished_at`. An old file without
    `status` does not count as good (the app also classes such a directory as needing a retranslation)."""
    return isinstance(result, dict) and result.get("status") == "ok" and isinstance(result.get("finished_at"), str)


def read_result(out_dir: Path) -> dict | None:
    try:
        data = json.loads((out_dir / "result.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return data if isinstance(data, dict) else None


def segment_of(result: dict, pages: str | None) -> dict:
    """One part of the book, built from the `result` of the run that produced it. USD is None when the provider reports no price.

    `setup_s` is the time left over outside the measured steps (startup, checks, splicing); it does not scale with the amount of text."""
    timing = result.get("timing") or {}
    usage = result.get("usage") or {}

    def usd(*names: str) -> float | None:
        costs = [usage[n]["cost_usd"] for n in names if n in usage and usage[n].get("calls")]
        return None if any(c is None for c in costs) else round(sum(costs), 6)

    measured = sum(float(v) for k, v in timing.items() if k.endswith("_s") and isinstance(v, (int, float)))
    elapsed = float(result.get("elapsed_s") or 0)
    return {
        "pages": pages,
        "model": result.get("model"),
        "finished_at": result.get("finished_at") or datetime.now().astimezone().isoformat(timespec="seconds"),
        "translate_s": round(measured, 1),
        "setup_s": round(max(0.0, elapsed - measured), 1),
        "glossary_usd": usd("glossary"),
        "translate_usd": usd("draft", "review"),
    }


def first_run_of(old: dict) -> dict:
    """`first_run` of the new translation from the old result.json: the old one's own if present, otherwise the `FIRST_RUN_KEYS` keys
    that the old one (the first run) has."""
    return old.get("first_run") or {k: old[k] for k in FIRST_RUN_KEYS if k in old}


def segments_of(result: dict, total: int) -> list[dict]:
    """The parts of a `result.json`; a translation without `segments` counts as a single part."""
    segments = result.get("segments")
    if isinstance(segments, list) and segments:
        return segments
    return [segment_of(result, result.get("pages") or to_spec(range(total)))]


def stale_workdirs(out_dir: Path) -> None:
    """Temporary directories of an earlier append or rebuild that was hard-killed (SIGKILL)."""
    for p in out_dir.parent.glob(f".{out_dir.name}.*-*"):
        if p.is_dir() and (".append-" in p.name or ".rebuild-" in p.name):
            shutil.rmtree(p, ignore_errors=True)


def check_not_overwriting(out_dir: Path, pdf_total: int, pages_spec: str | None) -> None:
    """A normal run into a directory that already has more than one part must cover every translated page: otherwise it turns the
    remaining parts back into English."""
    old = read_result(out_dir)
    if not result_ok(old):
        return
    segments = old.get("segments")
    if not isinstance(segments, list) or len(segments) < 2:
        return
    missing = covered(old.get("pages"), old.get("total_pages") or pdf_total) - covered(pages_spec, pdf_total)
    if missing:
        raise BookError(
            f"{out_dir} đã có bản dịch của {len(segments)} phần (trang "
            f"{canonical(covered(old.get('pages'), pdf_total), pdf_total) or 'cả cuốn'}); lần dịch này không phủ trang {to_spec(missing)} "
            f"nên sẽ làm chúng trở lại tiếng Anh. Dùng --append để dịch thêm trang mới, hoặc đặt --pages phủ mọi trang đã dịch"
        )


@dataclasses.dataclass
class BookJob:
    """One append or per-page rebuild, wrapped around `pipeline._run` in a temporary directory next to `out_dir`. `old` is the existing
    result.json (read from disk, still a dict), `pages` the pages run this time (0-based), `glossary` the book's glossary, `start` the
    `time.monotonic()` value when the command started (`elapsed_s`)."""

    pdf: Path
    settings: Settings
    opts: TranslateOptions
    progress: Progress
    out_dir: Path
    old: dict
    pages: list[int]
    glossary: Path
    start: float


@dataclasses.dataclass
class Book:
    """A book that passed the input checks: its current state and the pages to translate."""

    out_dir: Path
    name: str
    total: int
    old: dict
    sha: str
    new_pages: list[int]
    book_rev: int
    redo_pages: list[int] = dataclasses.field(default_factory=list)  # already translated pages translated again (`--retranslate`)

    @property
    def run_pages(self) -> list[int]:
        """Every page run this time (0-based): new pages and retranslated pages."""
        return sorted(set(self.new_pages) | set(self.redo_pages))


def open_book(pdf: Path, out_dir: Path, pages_spec: str | None, retranslate: str | None = None) -> Book:
    """Input checks for `--append`; raises BookError when the append cannot be done. With `retranslate`, the already translated pages of
    `pages_spec` are run again too (`Book.redo_pages`) instead of being skipped."""
    if not pages_spec or not pages_spec.strip():
        raise BookError("--append cần --pages: hãy chọn trang cần dịch thêm")
    old = read_result(out_dir)
    if not result_ok(old):
        raise BookError(f"chưa có bản dịch tốt trong {out_dir} để dịch thêm: hãy dịch phần đầu trước")
    name = pdf.stem
    if not (out_dir / f"{name}.vi.mono.pdf").is_file():
        raise BookError(f"thiếu PDF bản dịch trong {out_dir}: hãy dịch lại từ đầu")
    memory = TranslationMemory(out_dir / MEMORY_FILE, source_lang=old.get("source_lang") or "en")
    if not memory.load() or not len(memory) or parmap.read_map(out_dir) is None:
        raise BookError(
            f"bản dịch trong {out_dir} làm trước khi có bộ nhớ dịch và bản đồ đoạn nên không dịch thêm được: {RETRANSLATE_HINT}"
        )
    if not (out_dir / f"{name}.glossary.csv").is_file():
        raise BookError(f"thiếu bảng thuật ngữ của cuốn sách trong {out_dir}: {RETRANSLATE_HINT}")
    if old.get("input") and Path(old["input"]).resolve() != pdf.resolve():
        raise BookError(f"{pdf.name} không phải cuốn sách của bản dịch này (bản dịch làm từ {old['input']})")
    total = splice.page_count(pdf)
    if old.get("total_pages") not in (None, total):
        raise BookError(f"{pdf.name} có {total} trang, bản dịch làm từ file {old['total_pages']} trang: không phải cùng một cuốn")
    sha = sha256_of(pdf) or ""
    known = old.get("source_sha256")
    if not known:
        try:
            known = (
                json.loads((out_dir / f"{name}.glossary.report.json").read_text(encoding="utf-8")).get("fingerprint", {}).get("pdf_sha256")
            )
        except (OSError, ValueError, AttributeError):
            known = None
    if known and known != sha:
        raise BookError(f"{pdf.name} đã đổi nội dung so với lúc dịch (khác sha256): không dịch thêm vào bản dịch cũ được")
    try:
        chosen = parse_pages(pages_spec, total)
    except ValueError as e:
        raise BookError(f"--pages sai: {e}") from e
    if not chosen:
        raise BookError(f'--pages "{pages_spec}" không có trang nào trong tài liệu ({total} trang)')
    done = covered(old.get("pages"), total)
    fresh = sorted(set(chosen) - done)
    redo = sorted(set(chosen) & done) if retranslate else []
    if not fresh and not redo:
        raise BookError(f"các trang {to_spec(chosen)} đã được dịch rồi, không có trang mới để dịch thêm")
    map_rev = (parmap.read_map(out_dir) or {}).get("book_rev", 0)
    if map_rev != old.get("book_rev", 0):
        raise BookError(
            f"paragraphs.json (lần commit {map_rev}) và result.json (lần commit {old.get('book_rev', 0)}) không cùng một lần dịch, có thể "
            f"do app bị tắt cứng lúc đang ghi: hãy dựng lại bản dịch trước"
        )
    return Book(out_dir, name, total, old, sha, fresh, int(old.get("book_rev", 0)) + 1, redo)


def _merge_cache(old: Path, work: Path) -> None:
    """Image-page redraw cache: old entries are kept, the run's new entries win. The child run does not read the cache (it ignores the
    cache), so its file holds only new entries."""
    try:
        base = json.loads(old.read_text(encoding="utf-8"))
        extra = json.loads(work.read_text(encoding="utf-8")) if work.is_file() else {"version": base.get("version"), "entries": {}}
    except (OSError, ValueError):
        return
    if base.get("version") != extra.get("version"):
        return
    atomic_write_text(
        work,
        json.dumps({"version": base["version"], "entries": {**base.get("entries", {}), **extra.get("entries", {})}}, ensure_ascii=False),
    )


def fail_on_request_errors(result: RunResult, work: Path, action: str) -> None:
    """Stricter than the check inside every run (`ProxyState.failure`, which ends the run when a paragraph has no answer): the pages of a
    child run (`action`: "dịch thêm", "dựng lại") do not replace those of a good translation if any request failed at all, also one that
    was repeated with success or that the provider refused. Write the error result.json into `work` (the caller copies it to
    last-run.json), then raise."""
    assert result.proxy_stats is not None  # set once `_run` returns (the translate step writes it in `finally`)
    errors = result.proxy_stats["errors"]
    if errors:
        result.status = "error"
        result.error = f"{errors} request tới nhà cung cấp bị lỗi trong lúc {action}; giữ nguyên bản dịch cũ"
        (work / "result.json").write_text(dump_result(result, indent=2), encoding="utf-8")
        raise RuntimeError(result.error)


def run_append(pdf: Path, settings: Settings, opts: TranslateOptions, progress: Progress) -> RunResult:
    """Append `opts.pages` to the book in `opts.out_dir`. The caller (`pipeline.translate`) emits the `done` event."""
    from . import pipeline as P

    start = time.monotonic()
    pdf = pdf.resolve()
    if opts.out_dir is None:
        raise BookError("--append cần --out: thư mục của bản dịch đã có")
    if opts.rebuild or opts.ignore_cache:
        raise BookError("--append không đi cùng --rebuild hay --ignore-cache")
    out_dir = opts.out_dir.resolve()
    stale_workdirs(out_dir)
    book = open_book(pdf, out_dir, opts.pages, opts.retranslate)
    name, total, old = book.name, book.total, book.old
    job = BookJob(pdf, settings, opts, progress, out_dir, old, book.run_pages, out_dir / f"{name}.glossary.csv", start)
    new_spec, redo_spec = to_spec(book.new_pages), to_spec(book.redo_pages)
    work = out_dir.parent / f".{out_dir.name}.append-{uuid.uuid4().hex[:8]}"
    work.mkdir(parents=True)
    log = progress.log
    try:
        for fname in SEED:
            if (out_dir / fname).is_file():
                shutil.copyfile(out_dir / fname, work / fname)
        if book.redo_pages:
            _forget_redo_pages(book, work, opts.retranslate == "fresh", log)
        glossary_opts: dict = {"glossary": None, "glossary_pages": new_spec or None}
        if not book.new_pages:  # only retranslated pages: no new terms to extract, the run uses a copy of the book's table
            shutil.copyfile(job.glossary, work / job.glossary.name)
            glossary_opts = {"glossary": work / job.glossary.name}
        run_opts = dataclasses.replace(
            opts,
            out_dir=work,
            pages=to_spec(book.run_pages),
            **glossary_opts,
            book_glossary=job.glossary,
            append=False,
            appending=True,
            rebuild=False,
            replay_memory=True,
            spliced=True,
            ignore_cache=True,
        )
        what = " và ".join(
            part for part in (f"dịch thêm trang {new_spec}" if new_spec else "", f"dịch lại trang {redo_spec}" if redo_spec else "") if part
        )
        log(
            f"== {what[:1].upper()}{what[1:]} trong cuốn sách ({total} trang; đã dịch: "
            f"{canonical(covered(old.get('pages'), total), total) or 'cả cuốn'}) trong thư mục tạm {work}"
        )
        try:
            result = P._run(pdf, settings, run_opts, progress)
            fail_on_request_errors(result, work, "dịch thêm")
            if result.paragraph_map_error:
                raise RuntimeError(f"không dựng được bản đồ đoạn của các trang mới ({result.paragraph_map_error}); giữ nguyên bản dịch cũ")
            progress.progress("translate", 100.0, message="Ghép trang vào cuốn sách")
            _merge_into_work(pdf, book, work)
        except BaseException:
            failed = work / "result.json"
            if failed.is_file():
                shutil.copyfile(failed, out_dir / "last-run.json")  # a failed or cancelled append must not hide the existing translation
            raise
        result = _commit(job, book, work, result)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return result


def _forget_redo_pages(book: Book, work: Path, fresh: bool, log) -> None:
    """Drop from the run's copy of the translation memory the paragraphs of the retranslated pages that must call the LLM again: with
    `--retranslate fresh` every paragraph found only on those pages; with `reuse` only those containing a glossary term the user changed
    since the last rebuild (replaying them would keep the old term). A paragraph that also appears on a page not run this time (a running
    head) keeps its translation: translating it again would change the text of that page at the next rebuild. A paragraph with a hand
    edit keeps it too: the edit wins without an LLM call, so nothing would refill the memory but the edited text itself."""
    old_map = parmap.read_map(book.out_dir) or {"paragraphs": []}
    redo_1 = {i + 1 for i in book.redo_pages}
    run_1 = {i + 1 for i in book.run_pages}
    on_redo = {r["source_key"] for r in old_map["paragraphs"] if r["page"] in redo_1}
    elsewhere = {r["source_key"] for r in old_map["paragraphs"] if r["page"] not in run_1}
    candidates = on_redo - elsewhere - set(edits.load_overrides(book.out_dir)[0])
    memory = TranslationMemory(work / MEMORY_FILE, source_lang=book.old.get("source_lang") or "en")
    if not candidates or not memory.load():
        return
    if fresh:
        dropped = memory.drop_keys(candidates)
        log(f"== Dịch lại bằng câu mới: bỏ {dropped} đoạn của trang {to_spec(book.redo_pages)} khỏi bộ nhớ dịch")
    else:
        changed = edits.changed_terms(edits.load_user_glossary(book.out_dir), edits.load_applied(book.out_dir))
        dropped = memory.drop_keys(candidates & memory.keys_matching(changed)) if changed else 0
        if dropped:
            log(f"== Thuật ngữ đã sửa: dịch lại {dropped} đoạn của trang {to_spec(book.redo_pages)} có thuật ngữ đó")
    if dropped:
        memory.save()


def _merge_into_work(pdf: Path, book: Book, work: Path, mode: str = "append") -> None:
    """All merging and splicing happens in the temporary directory: `out_dir` is not touched yet. It may take as long as it needs; on
    failure the whole temporary directory is discarded."""
    out_dir, name, total = book.out_dir, book.name, book.total
    new_idx = book.run_pages
    # PDF: splice the new pages into a copy of the book
    target = work / f"{name}.vi.mono.pdf"
    base = out_dir / f"{name}.vi.mono.pdf"
    if target.is_file() and base.is_file():
        merged = target.with_name(target.name + ".merged")
        splice.splice_pages(base, target, new_idx, total, merged)
        os.replace(merged, target)
    elif base.is_file():
        raise RuntimeError(f"lần dịch thêm không tạo {target.name}")
    # paragraph map
    old_map, new_map = parmap.read_map(out_dir), parmap.read_map(work)
    if old_map is None or new_map is None:
        raise RuntimeError("thiếu bản đồ đoạn để gộp")
    pages_1 = {i + 1 for i in new_idx}
    records = parmap.merge_records(old_map["paragraphs"], new_map["paragraphs"], pages_1)
    started = datetime.fromisoformat(new_map["run_started_at"]).timestamp() if new_map.get("run_started_at") else time.time()
    parmap.write_map(work, pdf.name, records, started, book_rev=book.book_rev)
    # translation memory: the copy in the temporary directory has the old entries (seeded at start) plus the new ones; every
    # paragraph of the map must have an entry
    memory = TranslationMemory(work / MEMORY_FILE, source_lang=book.old.get("source_lang") or "en")
    if not memory.load() or any(r["source_key"] not in memory.sources() for r in records):
        raise RuntimeError("bộ nhớ dịch sau khi gộp thiếu mục của bản đồ đoạn")
    # glossary and its report
    glossary_name = f"{name}.glossary.csv"
    report_new, report_old = work / f"{name}.glossary.report.json", out_dir / f"{name}.glossary.report.json"
    if mode == "append" and book.new_pages and report_new.is_file():
        merged_report = merge_book_reports(_load_json(report_old), _load_json(report_new), to_spec(book.new_pages))
        report_new.write_text(json.dumps(merged_report, ensure_ascii=False, indent=2), encoding="utf-8")
    if not (work / glossary_name).is_file():
        shutil.copyfile(out_dir / glossary_name, work / glossary_name)
    # review log and image-page cache
    old_review = out_dir / REVIEW_FILE
    if old_review.is_file():
        fresh = (work / REVIEW_FILE).read_text(encoding="utf-8") if (work / REVIEW_FILE).is_file() else ""
        atomic_write_text(work / REVIEW_FILE, old_review.read_text(encoding="utf-8") + fresh)
    if (out_dir / CACHE_FILE).is_file():
        _merge_cache(out_dir / CACHE_FILE, work / CACHE_FILE)


def _load_json(path: Path) -> dict:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def _commit(job: BookJob, book: Book, work: Path, result: RunResult, mode: str = "append") -> RunResult:
    """Swap the temporary directory into `out_dir`: inside the SIGTERM-deferred region only `os.replace` remains, `result.json` is
    swapped last.

    `mode` "append": the new pages add one part to `segments`. "rebuild": the rebuilt pages are already in the book; `segments` stays
    as is (the first run's cost is not replaced by the near-zero replay cost) and glossary edits are recorded as applied."""
    from . import pipeline as P

    out_dir, total, old = book.out_dir, book.total, book.old
    final = RunResult.from_data(json.loads(dump_result(result).replace(str(work), str(out_dir))))
    assert final.run_id is not None  # `_run` sets it when creating the result
    if mode == "append":
        final.segments = segments_of(old, total)
        if book.new_pages:  # a run of retranslated pages only adds no part: its cost says nothing about translating new pages
            final.segments = [*final.segments, segment_of(result_data(final), to_spec(book.new_pages))]
            final.appended = to_spec(book.new_pages)
        if book.redo_pages:
            final.retranslated = to_spec(book.redo_pages)
            final.retranslate_mode = job.opts.retranslate
    else:
        final.segments = segments_of(old, total)
        final.rebuild = True
        final.rebuilt_pages = to_spec(book.new_pages)
    final.pages = canonical(covered(old.get("pages"), total) | set(book.new_pages), total)
    final.out_dir = str(out_dir)
    final.total_pages = total
    final.source_sha256 = book.sha
    final.source_lang = old.get("source_lang") or "en"  # like source_sha256: belongs to the book, does not change with an append
    final.book_rev = book.book_rev
    final.first_run = first_run_of(old)
    final.run_ids = [*(old.get("run_ids") or []), final.run_id]  # review logs of every run that still contributes to this translation
    merged_map = parmap.read_map(work)  # the merged map: page 1 may not be part of this run
    title = P.document_title(Path(final.input), merged_map["paragraphs"] if merged_map else [])
    final.title, final.title_vi = title["title"], title["title_vi"]
    downloading = job.opts.run.download_s if job.opts.run else 0.0  # first-use files: not time this translation takes
    final.elapsed_s = round(time.monotonic() - job.start - downloading)
    final.finished_at = datetime.now().astimezone().isoformat(timespec="seconds")
    with cancel_deferred():
        skip = NOT_COMMITTED if mode == "append" else NOT_COMMITTED_REBUILD
        for src in sorted(work.iterdir()):
            if src.is_file() and src.name not in skip:
                os.replace(src, out_dir / src.name)
        with open(out_dir / "run.log", "a", encoding="utf-8") as f:
            f.write((work / "run.log").read_text(encoding="utf-8") if (work / "run.log").is_file() else "")
        atomic_write_text(out_dir / "result.json", dump_result(final, indent=2))
    return final


def rebuild_pages(job: BookJob) -> RunResult:
    """Rebuild only pages `job.pages` (0-based) of a translated book: run them in a temporary directory with the translation memory
    replayed and the user's edits, splice them into the book's PDF (replacing exactly those pages), merge the paragraph map by page,
    then swap. The other pages keep their files untouched. The caller emits the `done` event."""
    from . import pipeline as P

    pdf, out_dir, old, pages, glossary, progress = job.pdf, job.out_dir, job.old, job.pages, job.glossary, job.progress
    name = pdf.stem
    total = old.get("total_pages") or splice.page_count(pdf)
    work = out_dir.parent / f".{out_dir.name}.rebuild-{uuid.uuid4().hex[:8]}"
    work.mkdir(parents=True)
    spec = to_spec(pages)
    try:
        for fname in P.REBUILD_SEED:
            if (out_dir / fname).is_file():
                shutil.copyfile(out_dir / fname, work / fname)
        shutil.copyfile(glossary, work / glossary.name)
        if glossary.with_suffix(".report.json").is_file():
            shutil.copyfile(glossary.with_suffix(".report.json"), work / glossary.with_suffix(".report.json").name)
        run_opts = dataclasses.replace(
            job.opts,
            out_dir=work,
            glossary=work / glossary.name,
            pages=spec,
            ignore_cache=True,
            rebuild=False,
            append=False,
            replay_memory=True,
            spliced=True,
        )
        progress.log(
            f"== Dựng lại trang {spec} ({len(pages)}/{len(covered(old.get('pages'), total))} "
            f"trang đã dịch) từ bộ nhớ dịch trong thư mục tạm {work}"
        )
        book = Book(out_dir, name, total, old, old.get("source_sha256") or sha256_of(pdf) or "", pages, int(old.get("book_rev", 0)) + 1)
        try:
            result = P._run(pdf, job.settings, run_opts, progress)
            fail_on_request_errors(result, work, "dựng lại")
            if result.paragraph_map_error:
                raise RuntimeError(
                    f"không dựng được bản đồ đoạn của các trang dựng lại ({result.paragraph_map_error}); giữ nguyên bản dịch cũ"
                )
            progress.progress("translate", 100.0, message="Ghép các trang dựng lại vào cuốn sách")
            _merge_into_work(pdf, book, work, "rebuild")
        except BaseException:
            failed = work / "result.json"
            if failed.is_file():
                shutil.copyfile(failed, out_dir / "last-run.json")
            raise
        result = _commit(job, book, work, result, "rebuild")
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return result


__all__ = [
    "BookError",
    "Book",
    "BookJob",
    "open_book",
    "run_append",
    "rebuild_pages",
    "segment_of",
    "segments_of",
    "check_not_overwriting",
    "stale_workdirs",
    "norm",
]
