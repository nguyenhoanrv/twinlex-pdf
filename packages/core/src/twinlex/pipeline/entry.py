"""Entry point of the `translate` command: one call to `translate` is one line in `runs.jsonl` and one `done` event."""

import dataclasses
from pathlib import Path

from .. import book as _book, source_lang as _lang, splice
from ..config import Settings
from ..contracts_io import RunResult
from ..events import Progress
from ..file_errors import check_input
from ..runs import Run
from .context import TranslateOptions
from .orchestrator import _run
from .rebuild import _rebuild
from .steps import assets


def translate(pdf: Path, settings: Settings, opts: TranslateOptions, progress: Progress | None = None) -> RunResult:
    """Translates one PDF (or rebuilds it if `opts.rebuild`, appends to it if `opts.append`). Always writes `result.json` (even on error or
    cancel, with the matching `status`) before raising; only an input refused by `check_input` raises with neither. Each call writes exactly
    one line to `runs.jsonl` (see runs.py), before the `done` event."""
    progress = progress or Progress()
    check_input(pdf.resolve())  # before anything is read or paid for; a refused input leaves no run behind
    kind = "append" if opts.append else "rebuild" if opts.rebuild else "translate"
    home = opts.out_dir.resolve() if opts.out_dir else None if opts.append else (pdf.resolve().parent / f"{pdf.stem}-vi").resolve()
    opts = dataclasses.replace(opts, source_lang=_resolve_source_lang(pdf.resolve(), home, opts, progress))
    run = Run(
        kind=kind, home=home, model=settings.model, review_model=settings.review_model if opts.review else None, fresh=opts.ignore_cache
    )
    opts = dataclasses.replace(opts, run=run)
    progress.set_cost_source(run.cost)
    status = "error"
    try:
        if opts.append:
            result = _book.run_append(pdf, settings, opts, progress)
        elif opts.rebuild:
            result = _rebuild(pdf, settings, opts, progress)
        else:
            assert home is not None
            _book.check_not_overwriting(
                home, splice.page_count(pdf), opts.pages
            )  # a plain translation must not overwrite a book translated in several parts
            result = _run(pdf, settings, opts, progress)
        status = "ok"
    except KeyboardInterrupt:
        status = "cancelled"
        raise
    finally:
        try:
            run.write(status)
            if status == "ok" and run.resume is not None:
                run.resume.discard()  # the run finished: the partial work is no longer needed
        except OSError as e:  # failing to write the run ledger does not spoil a finished translation
            progress.log(f"   cảnh báo: không ghi được sổ lần chạy hoặc dọn phần dở dang: {e}")
    progress.done(result)
    return result


def _resolve_source_lang(pdf: Path, home: Path | None, opts: TranslateOptions, progress: Progress) -> str:
    """The run's source language: `en` or `ja`. Rebuild and append use the language of the existing translation (no re-detection: new
    all-Latin pages of a Japanese book must not turn it into `en`); errors only when an explicitly passed flag differs from the old one."""
    if opts.rebuild or opts.append:
        old = _book.read_result(home) if home is not None else None
        old_lang = ((old or {}).get("source_lang") or _lang.DEFAULT) if old else None
        if opts.source_lang == "auto" or old_lang is None:
            return old_lang or (_lang.DEFAULT if opts.source_lang == "auto" else opts.source_lang)
        if opts.source_lang != old_lang:
            raise RuntimeError(
                f"bản dịch trong {home} có nguồn {_lang.NAMES[old_lang]}, không "
                f"dịch thêm hay dựng lại bằng --source-lang {opts.source_lang} được"
            )
        return old_lang
    lang, how = _lang.resolve(opts.source_lang, pdf, opts.pages, opts.ocr, progress.log, lambda: assets.before_detecting_language(progress))
    progress.log(f"== Ngôn ngữ nguồn: {_lang.NAMES[lang]} ({how})")
    return lang
