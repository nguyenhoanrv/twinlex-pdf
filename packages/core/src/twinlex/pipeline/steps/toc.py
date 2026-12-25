"""Contents step: rebuild the table-of-contents pages, following the original page's columns, on BabelDOC's output PDFs."""

import time
from pathlib import Path

from ... import source_lang as _lang
from ...llm import stops_run
from ..context import RunContext


def run(ctx: RunContext, pdf: Path, outputs: list[Path], page_indexes: list[int] | None, ocr: Path | None = None) -> None:
    """Rebuilds the contents pages, following the original page's columns, in `outputs` (BabelDOC's Vietnamese PDF); a failure
    does not lose the translation already made.

    `pdf` is the PDF the pages are built from (the OCRed copy of a scanned PDF); `ocr` is the OCRed copy, if any."""
    assert ctx.glossary is not None and ctx.state is not None
    log, result, state = ctx.progress.log, ctx.result, ctx.state
    toc_start = time.monotonic()
    if not ctx.image_pages:  # with image pages this step runs in the middle of the stage, before they are redrawn
        ctx.finishing("Dựng lại trang mục lục", 0.1)
    if outputs:
        try:  # no separate stage event: the app's stage contract is ocr, glossary, translate
            from ...tocpage import retouch_contents

            result.toc = report = retouch_contents(
                pdf, outputs, page_indexes, state, ctx.glossary, _lang.system_prompt(state.source_lang), log, ocr, ctx.settings.workers
            )
            ctx.map_rows["toc"] = report.pop("rows", [])  # rows for the paragraph map, not written to result.json
            if report["pages"]:
                log(f"== Mục lục: đã dựng lại trang {', '.join(map(str, report['pages']))}")
        except Exception as e:  # noqa: BLE001 - a failure in this step must not lose the BabelDOC translation already made
            if stops_run(e):
                raise
            result.toc = {"error": str(e)}
            log(f"   bỏ qua bước dựng lại mục lục: {e}")
    ctx.timing["toc_s"] = round(time.monotonic() - toc_start, 1)
