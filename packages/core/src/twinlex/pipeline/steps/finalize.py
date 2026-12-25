"""Last step of a translation: output file names, document title, cost, `segments`, saving the translation memory."""

import os
import time
from pathlib import Path
from typing import cast

from ... import book as _book, edits, parmap
from ...contracts_io import result_data
from ...pages import canonical, covered
from ...runs import billing_of, usage_of
from ..context import MEMORY_FILE, RunContext


def document_title(pdf: Path, records: list[dict]) -> dict:
    """`title` and `title_vi` of result.json, without calling the LLM: the title paragraphs on page 1 of the paragraph map (the translation
    is the translation of those same paragraphs); failing that, the title in the PDF metadata if it differs from the file name (`title_vi`
    null); failing that too, both null."""
    found = parmap.title_of(records)
    if found:
        return {"title": found[0], "title_vi": found[1] or None}
    try:
        import pymupdf

        with pymupdf.open(str(pdf)) as doc:
            meta = " ".join(str((doc.metadata or {}).get("title") or "").split())
    except Exception:  # noqa: BLE001 - a PDF readable for translation with broken metadata simply has no title
        meta = ""
    if meta and meta.casefold() not in {pdf.stem.casefold(), pdf.name.casefold()}:
        return {"title": meta, "title_vi": None}
    return {"title": None, "title_vi": None}


def collect_outputs(ctx: RunContext) -> None:
    """Names the output files after the original PDF and records `outputs`; having no file at all is an error."""
    assert ctx.state is not None
    source, name, out_dir, result, state = ctx.source, ctx.name, ctx.out_dir, ctx.result, ctx.state
    if source != ctx.pdf and result.ocr:  # pdf2zh_next names outputs after the OCRed file: drop the .ocr suffix from the output names
        for p in ctx.translated_pdfs(source.stem):
            p.replace(out_dir / f"{name}.vi.mono.pdf")
    result.outputs = [str(p) for p in ctx.translated_pdfs(name)]
    if not result.outputs:  # check that the file came out rather than rely only on the finish event
        detail = f" ({state.stats['errors']} request tới nhà cung cấp bị lỗi)" if state.stats["errors"] else ""
        raise RuntimeError(f"{'không' if ctx.image_pages else 'pdf2zh_next không'} tạo được PDF{detail}; xem {ctx.run_log}")
    result.proxy_stats = dict(state.stats)


def run(ctx: RunContext, records: list[dict]) -> None:
    """Document title, cost of every call, `segments`; saves the new translation memory over the old one and logs the summary line."""
    assert ctx.state is not None and ctx.memory is not None
    log, opts, result, memory = ctx.progress.log, ctx.opts, ctx.result, ctx.memory
    ctx.finishing("Ghi kết quả", 1.0)
    title = document_title(ctx.pdf, records)
    result.title, result.title_vi = title["title"], title["title_vi"]
    # After the paragraph map (that pass may call the LLM for missing paragraphs): the cost of every call of the run. A skipped pass made no
    # calls, so it does not count.
    usage, cost = usage_of(ctx.run.llms)
    result.usage, result.cost_usd, result.billing = usage, cost, billing_of(usage)
    if result.cost_usd is None and result.billing == "api":
        result.cost_note = "có lượt không biết giá (nhà cung cấp không báo giá và danh mục không có giá của model)"
    ctx.progress.set_cost_source(
        lambda cost=result.cost_usd: cost
    )  # pin it: later events (the append's page splicing) carry exactly the result's total
    if not opts.appending:
        edits.save_applied(ctx.out_dir, ctx.user_terms)
    memory.save(force=True)
    # the run succeeded: the new memory replaces the old one (the run's memory always has a file)
    os.replace(cast(Path, memory.path), ctx.out_dir / MEMORY_FILE)
    result.elapsed_s = round(time.monotonic() - ctx.start)
    result.segments = [_book.segment_of(result_data(result), canonical(covered(opts.pages, ctx.total_pages), ctx.total_pages))]
    total_in = sum(u["prompt_tokens"] for u in usage.values())
    total_out = sum(u["completion_tokens"] for u in usage.values())
    cost_text = "" if cost is None else f" | ≈ {cost:.4f} USD"
    log(f"== Xong sau {result.elapsed_s} s | proxy: {ctx.state.stats} | tokens vào={total_in} ra={total_out}{cost_text}")
    for p in result.outputs or []:
        log(f"   {p}")
