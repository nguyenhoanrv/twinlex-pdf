"""Figure-label step: OCR the text in bitmap figures of text pages, translate it, then redraw the translated labels on the output PDFs."""

import time
from pathlib import Path

from ... import source_lang as _lang
from ...config import Settings
from ...contracts_io import RunResult, result_data
from ...events import Progress
from ...llm import stops_run
from ...review import ProxyState
from ...runs import Run
from ..context import RunContext, TranslateOptions


def run(ctx: RunContext, outputs: list[Path], page_indexes: list[int] | None) -> None:
    """Translates the text in bitmap figures of text pages and redraws it on `outputs` (the Vietnamese PDF); a failure does not lose the
    translation already made."""
    assert ctx.glossary is not None and ctx.state is not None
    log, result, state, settings, opts = ctx.progress.log, ctx.result, ctx.state, ctx.settings, ctx.opts
    start = time.monotonic()
    try:  # no separate stage event: the app's stage contract is ocr, glossary, translate
        from ...imagepage import ocr_available
        from ...imagepage.figures import (
            find_figures,
            translate_figures,
        )  # imported inside the function: tests replace the module's `translate_figures` with a fake
        from ...imagepage.translate import PageTranslator

        if not outputs or not ocr_available():
            return
        figures = find_figures(ctx.pdf, page_indexes)
        if not figures:
            result.figures = {"found": 0, "drawn": []}
            return
        log(f"== Chữ trong hình: {len(figures)} hình dạng ảnh, đọc bằng OCR rồi dịch")

        def on_figure(done: int, total: int) -> None:
            if not ctx.image_pages:  # with image pages this step runs in the middle of the stage, before they are redrawn
                ctx.finishing(f"Dịch chữ trong hình ({done}/{total})", 0.2 + 0.3 * done / total)

        for llm in (state.llm, state.review_llm):  # drafts and reviews are both limited on this route
            llm.min_interval = 1.0 / settings.qps if settings.qps > 0 else 0.0
        translator = PageTranslator(
            state,
            ctx.glossary,
            cache_path=ctx.out_dir / "imagepage-cache.json",
            ignore_cache=opts.ignore_cache or opts.bypass_cache,
            log=log,
            source_lang=state.source_lang,
        )
        report = translate_figures(
            ctx.pdf, outputs, figures, translator, ctx.total_pages, _lang.vision_languages(state.source_lang), log, on_figure
        )
        ctx.map_rows["figure"] = report.pop("blocks", []) if len(report["skipped_outputs"]) < len(outputs) else []
        result.figures = report
        if report["drawn"]:
            log(
                f"   đã vẽ lại nhãn dịch trong {len(report['drawn'])} hình (trang "
                f"{', '.join(sorted({str(d['page']) for d in report['drawn']}, key=int))})"
            )
    except KeyboardInterrupt:
        raise
    except Exception as e:  # noqa: BLE001 - a failure in this step must not lose the BabelDOC translation already made
        if stops_run(e):
            raise
        result.figures = {"error": str(e)}
        log(f"   bỏ qua bước chữ trong hình: {e}")
    finally:
        ctx.timing["figures_s"] = round(time.monotonic() - start, 1)


def _figure_step(  # noqa: PLR0913 - keeps the interface for tests
    pdf: Path,
    outputs: list[Path],
    page_indexes: list[int] | None,
    state: ProxyState,
    glossary: Path,
    settings: Settings,
    opts: TranslateOptions,
    progress: Progress,
    timing: dict,
    result: dict,
    map_rows: dict,
    total_pages: int,
    out_dir: Path,
) -> None:
    """Old signature of the figure-label step (tests call it positionally): builds a `RunContext` carrying the caller's `result` (a dict,
    copied into a `RunResult` and copied back after the step), `timing` and `map_rows`, then runs `run`."""
    run_result = RunResult.from_data(result)
    ctx = RunContext(
        run=Run(kind="translate", home=out_dir, result=run_result),
        pdf=pdf,
        name=pdf.stem,
        out_dir=out_dir,
        run_log=out_dir / "run.log",
        settings=settings,
        opts=opts,
        progress=progress,
        source=pdf,
        total_pages=total_pages,
        timing=timing,
        map_rows=map_rows,
        glossary=glossary,
        state=state,
    )
    try:
        run(ctx, outputs, page_indexes)
    finally:
        result.update(result_data(run_result))
