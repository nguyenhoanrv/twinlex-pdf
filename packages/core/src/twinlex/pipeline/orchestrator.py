"""One full run (`_run`): open the log, create `result`, call the steps in order (`translate_steps`), write `result.json` and clean up."""

import dataclasses
import json
import logging
import shutil
import time
from datetime import datetime
from pathlib import Path
from typing import cast

from .. import __version__, babeldoc_child, book as _book
from ..babeldoc_tap import TAP_DIR
from ..config import Settings, redact
from ..contracts_io import RunResult, dump_result
from ..events import Progress, raise_if_cancelled
from ..file_errors import code_of
from ..llm import LLM, LLMError
from ..memory import atomic_write_text
from ..runs import Run, billing_of, usage_of
from .context import MEMORY_TMP, REVIEW_FILE, RunContext, TranslateOptions
from .run_log import close_run_log, open_run_log
from .steps import assets, detect, figures, finalize, glossary, memory, paragraph_map, toc, translate


def previous_ok(result_path: Path) -> bool:
    """The existing result.json belongs to a successful translation (`book.result_ok`) and its output files are still there."""
    try:
        old = json.loads(result_path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return False
    outputs = old.get("outputs") if isinstance(old, dict) else None
    return _book.result_ok(old) and isinstance(outputs, list) and any(isinstance(p, str) and Path(p).is_file() for p in outputs)


def prune_review_log(out_dir: Path, run_ids: list[str]) -> None:
    """Keeps only the lines of `review.jsonl` that belong to `run_ids` (broken lines are dropped too). Called after a plain translation has
    written a good result.json: before that the old translation is still the current one, so its review log must stay intact."""
    path = out_dir / REVIEW_FILE
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return
    keep = set(run_ids)
    kept = []
    for line in text.splitlines():
        try:
            rec = json.loads(line)
        except ValueError:
            continue
        if isinstance(rec, dict) and rec.get("run_id") in keep:
            kept.append(line + "\n")
    atomic_write_text(path, "".join(kept))


def _open_llms(ctx: RunContext) -> None:
    """The run's three LLMs (pass 0, draft, review) into `ctx.run.llms`."""
    settings = ctx.settings
    # pass 0 limits its own rate. Settings.from_env sets review_model and glossary_model (falls back to model)
    llm = LLM(cast(str, settings.glossary_model), qps=settings.qps, api_base=settings.api_base)
    # --qps counts drafts: each one is followed by its review, which adds no limit of its own
    draft_llm = LLM(settings.model, qps=settings.qps, api_base=settings.api_base)
    review_llm = LLM(cast(str, settings.review_model), qps=0, api_base=settings.api_base)
    ctx.run.llms = {"glossary": llm, "draft": draft_llm, "review": review_llm}
    ctx.progress.set_cost_source(ctx.run.cost)  # every event from here on carries the money spent by these three LLMs


def translate_steps(ctx: RunContext) -> None:
    """The steps of one translation, in order. A cancel stops the running step; if the step lost it, the next one does not start."""
    ctx.started_at = time.time()  # the map pass's IL file must be newer than this
    _open_llms(ctx)
    counts = detect.count_pages(ctx)
    detect.find_image_pages(ctx, counts)
    assets.before_reading_images(ctx)
    force_ocr = detect.read_image_pages(ctx)
    detect.ocr_scan(ctx, force_ocr)
    raise_if_cancelled()
    assets.before_layout(ctx)  # the last download, and still before the first paid call
    translate.prepare(ctx)
    glossary.run(ctx)
    raise_if_cancelled()
    overrides = memory.run(ctx)
    translate.run(ctx, overrides)
    raise_if_cancelled()
    if ctx.opts.toc and not ctx.image_pages:
        # scan: build pages from the OCRed PDF, whose deskewed (--deskew) image matches the text layer and BabelDOC's translation
        toc.run(
            ctx,
            ctx.source,
            ctx.translated_pdfs(ctx.source.stem),
            ctx.selected,
            ocr=ctx.source if ctx.source != ctx.pdf else None,
        )  # before the .ocr suffix is dropped from the output names
    if (
        ctx.opts.figure_labels and not ctx.image_pages and ctx.source == ctx.pdf
    ):  # scanned PDF: each page is an image with an OCR text layer, there are no separate figures to read
        figures.run(ctx, ctx.translated_pdfs(ctx.name), ctx.selected)
    raise_if_cancelled()
    translate.fail_on_untranslated(ctx)
    finalize.collect_outputs(ctx)
    records = paragraph_map.run(ctx)
    raise_if_cancelled()  # last check: `finalize` puts the new translation memory in place of the old one
    finalize.run(ctx, records)


def _new_result(pdf: Path, out_dir: Path, settings: Settings, opts: TranslateOptions, run: Run) -> RunResult:
    return RunResult.from_data(
        {
            "version": __version__,
            "status": "error",
            "input": str(pdf),
            "out_dir": str(out_dir),
            "pages": opts.pages,
            "model": settings.model,
            "review_model": settings.review_model if opts.review else None,
            "qps": settings.qps,
            "workers": settings.workers,
            "source_lang": opts.source_lang,
            "run_id": run.run_id,
            "run_ids": [run.run_id],  # append and rebuild join the old translation's run_ids at commit (book._commit, _rebuild)
        }
    )


def _write_result(result: RunResult, out_dir: Path, start: float) -> None:
    result.elapsed_s = round(time.monotonic() - start)
    result.finished_at = datetime.now().astimezone().isoformat(timespec="seconds")
    target = out_dir / "result.json"
    if result.status != "ok" and previous_ok(target):
        target = out_dir / "last-run.json"  # a failed or cancelled retranslation must not hide the good existing translation
    target.write_text(dump_result(result, indent=2), encoding="utf-8")


def _keep_previous(ctx: RunContext) -> Path | None:
    """A copy of the good translation's PDF: a plain translation writes over it long before it is known to succeed."""
    if ctx.run.kind != "translate" or not previous_ok(ctx.out_dir / "result.json"):
        return None
    current = ctx.out_dir / f"{ctx.name}.vi.mono.pdf"
    if not current.is_file():
        return None
    return Path(shutil.copyfile(current, ctx.out_dir / f".{ctx.name}.previous.pdf"))


def _finish(ctx: RunContext, file_handler: logging.FileHandler, saved_level: int) -> None:
    """The `finally` part of `_run`: money spent, partial work, close the log, write result.json, prune the old review log."""
    log, out_dir, run, result = ctx.progress.log, ctx.out_dir, ctx.run, ctx.result
    shutil.rmtree(out_dir / TAP_DIR, ignore_errors=True)  # still there after a failed or cancelled run
    (out_dir / MEMORY_TMP).unlink(missing_ok=True)  # the memory's working copy; partial work for a rerun lives in run.resume
    if "usage" not in result and run.llms:  # a failed or cancelled run still records the money spent
        result.usage, result.cost_usd = usage_of(run.llms)
        result.billing = billing_of(result.usage)
    if run.resume is not None:
        try:
            run.resume.save(force=True)
        except OSError as e:
            log(f"   cảnh báo: không ghi được phần dở dang {run.resume.path}: {e}")
    close_run_log(file_handler, saved_level)
    _write_result(result, out_dir, ctx.start)
    if run.kind == "translate" and result.status == "ok":
        # a finished plain translation is the new translation: drop the old one's review log. A failed or cancelled run leaves it
        # alone, since the old translation is still the current one
        try:
            prune_review_log(out_dir, result.run_ids or [])
        except OSError as e:  # the app already filters by run_ids, failing to prune only leaves the file bigger
            log(f"   cảnh báo: không dọn được nhật ký soát cũ {out_dir / REVIEW_FILE}: {e}")


def _run(pdf: Path, settings: Settings, opts: TranslateOptions, progress: Progress) -> RunResult:
    """One full run into `opts.out_dir`; does not emit the `done` event (the caller does)."""
    from ..bundled_assets import copy_babeldoc_assets

    copy_babeldoc_assets()  # core bundled in the app: the fonts it carries, so BabelDOC downloads none
    start = time.monotonic()
    pdf = pdf.resolve()
    name = pdf.stem
    out_dir = (opts.out_dir or pdf.parent / f"{name}-vi").resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    run_log = out_dir / "run.log"
    if opts.run is None:
        opts = dataclasses.replace(
            opts, run=Run(kind="translate", home=out_dir, model=settings.model, review_model=settings.review_model if opts.review else None)
        )
    run = opts.run
    assert run is not None
    run.started = True
    result = _new_result(pdf, out_dir, settings, opts, run)
    run.result = result
    previous: Path | None = None
    file_handler, saved_level = open_run_log(run_log)
    (out_dir / MEMORY_TMP).unlink(missing_ok=True)
    ctx = RunContext(
        run=run,
        pdf=pdf,
        name=name,
        out_dir=out_dir,
        run_log=run_log,
        settings=settings,
        opts=opts,
        progress=progress,
        source=pdf,
        start=start,
    )
    try:
        previous = _keep_previous(ctx)
        translate_steps(ctx)
        result.status = "ok"
    except KeyboardInterrupt:
        result.status = "cancelled"
        raise
    except BaseException as e:
        result.error = redact(str(e))
        if code := code_of(e):
            result.error_code = code
            if isinstance(e, LLMError) and run.resume is not None:  # a file problem says nothing about the model
                run.resume.stop(code)
        raise
    finally:
        babeldoc_child.discard()  # a run that ended before its translation
        if previous is not None:
            if result.status == "ok":
                previous.unlink(missing_ok=True)
            else:
                previous.replace(out_dir / f"{name}.vi.mono.pdf")
        _finish(ctx, file_handler, saved_level)
    return result
