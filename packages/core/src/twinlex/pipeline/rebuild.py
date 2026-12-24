"""Rebuilds an existing translation (`translate --rebuild`) from the translation memory plus the user's edits."""

import dataclasses
import json
import os
import shutil
import time
import uuid
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

from .. import book as _book, edits, parmap, splice
from ..config import Settings
from ..contracts_io import RunResult, dump_result
from ..events import Progress, cancel_deferred
from ..memory import TranslationMemory, atomic_write_text
from ..pages import covered
from ..runs import NO_USAGE, Run
from .context import REBUILD_KEEP, REBUILD_SEED, REVIEW_FILE, TranslateOptions
from .orchestrator import _run, previous_ok


@dataclass
class _Rebuild:
    """The translation being rebuilt: original PDF, output folder, old result.json (read from disk, still a dict), translation memory and
    glossary."""

    pdf: Path
    out_dir: Path
    old_path: Path
    old: dict
    memory: TranslationMemory
    glossary: Path


def _rebuild_glossary(out_dir: Path, name: str, old: dict) -> Path:
    glossary = out_dir / f"{name}.glossary.csv"
    if not glossary.is_file() and isinstance(old.get("glossary"), str) and Path(old["glossary"]).is_file():
        glossary = Path(old["glossary"])  # translation made with its own --glossary: use exactly the table it used
    if not glossary.is_file():
        raise RuntimeError(f"thiếu bảng thuật ngữ {glossary}: hãy dịch lại từ đầu thay vì dựng lại")
    return glossary


def _affected_pages(pdf: Path, out_dir: Path, old: dict, memory: TranslationMemory) -> tuple[set[int], set[int]]:
    """(pages to rebuild, translated pages), 0-based indexes."""
    # Rebuild only pages with a paragraph that differs from what it should be (hand edit, restore, edited term); others keep their file.
    total = old.get("total_pages") or splice.page_count(pdf)
    translated = covered(old.get("pages"), total)
    parmap_file = parmap.read_map(out_dir)
    if parmap_file is not None and parmap_file.get("book_rev", 0) == old.get("book_rev", 0):
        affected = {p - 1 for p in edits.affected_pages(out_dir, parmap_file["paragraphs"], memory)} & translated
        # BabelDOC splits paragraphs using the neighbouring pages too (paragraphs that cross pages): running a page alone can yield
        # different source text, so edits keyed by source text stop matching. Hence each page is rebuilt with its two translated
        # neighbours (from the memory, no LLM call).
        affected = {q for p in affected for q in (p - 1, p, p + 1)} & translated
        changed = edits.changed_terms(edits.load_user_glossary(out_dir), edits.load_applied(out_dir))
        if not affected and changed and memory.count_matching(changed):
            affected = set(translated)  # terms changed but the map points to no page: do not risk skipping, rebuild everything
    else:
        affected = set(translated)  # no usable paragraph map, or map and PDF from different commits: rebuild every translated page
    return affected, translated


def _rebuild(pdf: Path, settings: Settings, opts: TranslateOptions, progress: Progress) -> RunResult:
    """Rebuilds an existing translation from the translation memory plus the user's edits; only missing paragraphs call the LLM.

    Runs in a temporary folder next to the output folder and swaps it with the old one only on success: if the rebuild fails or is
    cancelled, the old translation (PDF, paragraph map, result.json) stays intact."""
    pdf = pdf.resolve()
    name = pdf.stem
    out_dir = (opts.out_dir or pdf.parent / f"{name}-vi").resolve()
    old_path = out_dir / "result.json"
    if not previous_ok(old_path):
        raise RuntimeError(f"chưa có bản dịch tốt trong {out_dir} để dựng lại: hãy dịch trước")
    _book.stale_workdirs(out_dir)
    old = json.loads(old_path.read_text(encoding="utf-8"))
    memory = TranslationMemory(out_dir / "translations.json", source_lang=opts.source_lang)
    if not memory.load() or not len(memory):
        raise RuntimeError("chưa có bộ nhớ dịch (translations.json) của bản dịch này: hãy dịch lại từ đầu thay vì dựng lại")
    glossary = _rebuild_glossary(out_dir, name, old)
    affected, translated = _affected_pages(pdf, out_dir, old, memory)
    if not affected:
        assert opts.run is not None
        return _rebuild_nothing(pdf, out_dir, old, progress, memory, opts.run)
    if affected != translated:
        return _book.rebuild_pages(_book.BookJob(pdf, settings, opts, progress, out_dir, old, sorted(affected), glossary, time.monotonic()))
    return _rebuild_all(_Rebuild(pdf, out_dir, old_path, old, memory, glossary), settings, opts, progress)


def _rebuild_all(job: _Rebuild, settings: Settings, opts: TranslateOptions, progress: Progress) -> RunResult:
    """Rebuilds every translated page in a temporary folder, then swaps it into `out_dir`."""
    out_dir, glossary = job.out_dir, job.glossary
    work = out_dir.parent / f".{out_dir.name}.rebuild-{uuid.uuid4().hex[:8]}"
    work.mkdir(parents=True)
    try:
        for fname in REBUILD_SEED:
            if (out_dir / fname).is_file():
                shutil.copyfile(out_dir / fname, work / fname)
        shutil.copyfile(glossary, work / glossary.name)
        if glossary.with_suffix(".report.json").is_file():
            shutil.copyfile(glossary.with_suffix(".report.json"), work / glossary.with_suffix(".report.json").name)
        rebuild_opts = dataclasses.replace(
            opts,
            out_dir=work,
            glossary=work / glossary.name,
            ignore_cache=True,
            rebuild=False,
            replay_memory=True,
            pages=opts.pages or job.old.get("pages"),
        )
        progress.log(f"== Dựng lại từ bộ nhớ dịch ({len(job.memory)} mục) trong thư mục tạm {work}")
        result = _replay(job, settings, rebuild_opts, progress, work)
        with cancel_deferred():
            result = _commit(job, work, result)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return result


def _replay(job: _Rebuild, settings: Settings, opts: TranslateOptions, progress: Progress, work: Path) -> RunResult:
    """The replay run in `work`; on failure or cancel its result.json becomes `out_dir`'s last-run.json."""
    try:
        result = _run(job.pdf, settings, opts, progress)
        _book.fail_on_request_errors(result, work, "dựng lại")
    except BaseException:
        failed = work / "result.json"
        if failed.is_file():
            shutil.copyfile(failed, job.out_dir / "last-run.json")  # a failed or cancelled rebuild must not hide the current translation
        raise
    return result


def _commit(job: _Rebuild, work: Path, result: RunResult) -> RunResult:
    """Swaps the files of `work` into `out_dir` and writes the final result.json; the caller holds off SIGTERM around this step
    (`cancel_deferred`)."""
    out_dir, old = job.out_dir, job.old
    if result.paragraph_map_error:
        (out_dir / parmap.FILE_NAME).unlink(missing_ok=True)  # the old map no longer matches the new PDF
    for src in sorted(work.iterdir()):
        if not src.is_file() or src.name in REBUILD_KEEP:
            continue
        if src.name in ("run.log", REVIEW_FILE):  # append to the old logs: earlier runs' lines still belong to this translation (run_ids)
            with open(out_dir / src.name, "a", encoding="utf-8") as f:
                f.write(src.read_text(encoding="utf-8"))
            continue
        if src.name == "result.json":
            continue
        os.replace(src, out_dir / src.name)
    # the new map belongs to the next commit: same number as result.json so the app and the core know both files come from the same rebuild
    rev = int(old.get("book_rev", 0)) + 1
    if (out_dir / parmap.FILE_NAME).is_file():  # the map was just swapped into out_dir
        stamped = json.loads((out_dir / parmap.FILE_NAME).read_text(encoding="utf-8"))
        stamped["book_rev"] = rev
        atomic_write_text(out_dir / parmap.FILE_NAME, json.dumps(stamped, ensure_ascii=False, indent=1))
    result = RunResult.from_data(json.loads(dump_result(result).replace(str(work), str(out_dir))))
    assert result.run_id is not None and result.total_pages is not None  # `_run` writes both (when creating result and when counting pages)
    result.book_rev = rev
    result.rebuild = True
    result.run_ids = [*(old.get("run_ids") or []), result.run_id]
    result.segments = _book.segments_of(old, result.total_pages)  # the first run's cost is not replaced by the near-zero replay cost
    if "source_sha256" in old:
        result.source_sha256 = old["source_sha256"]
    result.out_dir = str(out_dir)
    result.first_run = _book.first_run_of(old)
    atomic_write_text(job.old_path, dump_result(result, indent=2))
    return result


def _rebuild_nothing(pdf: Path, out_dir: Path, old: dict, progress: Progress, memory: TranslationMemory, run: Run) -> RunResult:
    """No page is affected: no BabelDOC run, no LLM call. Only records the term edits as applied (no page contains them) and rewrites
    result.json."""
    start = time.monotonic()
    run.started = True
    progress.log("== Không có thay đổi nào cần dựng lại: các trang giữ nguyên")
    edits.save_applied(out_dir, edits.load_user_glossary(out_dir))
    result = RunResult.from_data(
        {
            **old,
            "rebuild": True,
            "status": "ok",
            "rebuilt_pages": "",
            "elapsed_s": round(time.monotonic() - start),
            "finished_at": datetime.now().astimezone().isoformat(timespec="seconds"),
            "cost_usd": 0.0,
            "billing": "api",
            "proxy_stats": {
                "requests": 0,
                "reviewed": 0,
                "changed": 0,
                "rejected": 0,
                "passthrough": 0,
                "errors": 0,
                "override": 0,
                "memory": 0,
                "resume": 0,
                "llm_items": 0,
                "reviewed_items": 0,
                "changed_items": 0,
            },
            "run_id": run.run_id,
            "run_ids": [*(old.get("run_ids") or []), run.run_id],
            "usage": {"glossary": dict(NO_USAGE), "draft": dict(NO_USAGE), "review": dict(NO_USAGE)},
            "paragraph_map_llm_items": 0,
            "segments": _book.segments_of(old, old.get("total_pages") or splice.page_count(pdf)),
        }
    )
    result.first_run = _book.first_run_of(old)
    result.discard("cost_note")  # like the cost, about this no-op run
    result.discard("glossary_terms_changed")  # belongs to the previous run, not to this no-op run
    _, rejected = edits.load_overrides(out_dir, memory.sources())  # guard-rejected edits are still reported even though no page reran
    if rejected:
        result.override_rejected = rejected
    else:
        result.discard("override_rejected")
    atomic_write_text(out_dir / "result.json", dump_result(result, indent=2))
    return result
