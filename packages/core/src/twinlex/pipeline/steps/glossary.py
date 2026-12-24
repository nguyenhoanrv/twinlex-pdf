"""Pass 0: the run's glossary."""

import time
from typing import cast

from ...glossary import core_table, extract_glossary, fingerprint, merge_book_glossary, reusable_glossary
from ...pages import parse_pages
from ..context import RunContext


def run(ctx: RunContext) -> None:
    """Pass 0: use the given glossary, reuse the previous one, or extract and review one from `ctx.source` (the PDF with a text layer).
    Sets the CSV path on `ctx.glossary`.

    The table is reviewed even when `opts.review` is off: it costs a call or two, and a wrong term would be wrong in the whole document."""
    log, opts, settings, progress, result = ctx.progress.log, ctx.opts, ctx.settings, ctx.progress, ctx.result
    glossary = opts.glossary
    if glossary is None:
        glossary = ctx.out_dir / f"{ctx.name}.glossary.csv"
        glossary_start = time.monotonic()
        core_csv = opts.core or core_table(opts.source_lang)
        model = cast(str, settings.glossary_model)  # Settings.from_env sets review_model and glossary_model (falls back to model)
        expected = fingerprint(ctx.pdf, opts.pages, core_csv, model, True, source_lang=opts.source_lang)
        earlier = ctx.run.resume.earlier_models if ctx.run.resume is not None else []
        result.glossary_report = str(glossary.with_suffix(".report.json"))
        if not opts.ignore_cache and not opts.appending and reusable_glossary(glossary, expected, earlier):
            log(f"== Lượt 0: dùng lại bảng thuật ngữ {glossary} (cùng PDF, trang, bảng ngành, model và phiên bản)")
            result.glossary_reused = True
        else:
            progress.stage("glossary", "Rút và soát bảng thuật ngữ")
            log(f"== Lượt 0: rút và soát bảng thuật ngữ (model: {settings.glossary_model}) -> {glossary}")
            glossary_spec = opts.glossary_pages or opts.pages  # appending with retranslated pages: terms come from the new pages only
            page_indexes = parse_pages(glossary_spec, ctx.total_pages)
            report = extract_glossary(
                ctx.source,
                glossary,
                ctx.run.llms["glossary"],
                core_csv=core_csv,
                workers=settings.workers,
                review=True,
                log=log,
                progress=progress.callback("glossary"),
                pages=page_indexes,
                pages_spec=glossary_spec,
                identity=ctx.pdf,
                resume=ctx.run.resume,
                source_lang=opts.source_lang,
            )
            result.glossary_usage = report["usage"]
            if opts.appending:  # the book's table: existing rows keep their translation, new rows are added
                merge_book_glossary(opts.book_glossary, glossary, glossary)
        ctx.timing["glossary_s"] = round(time.monotonic() - glossary_start, 1)
    result.glossary = str(glossary)
    ctx.glossary = glossary
