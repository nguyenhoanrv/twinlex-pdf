"""Paragraph map (`paragraphs.json`): a side pass that takes BabelDOC's IL, plus rows of contents pages, image pages and figure labels."""

import dataclasses
import shutil
import time
import uuid

from ... import parmap
from ...events import Progress
from ...memory import source_key
from ..context import RunContext
from . import retouch
from .translate import BabeldocPass, babeldoc_cache_dir, babeldoc_run


class _QuietProgress(Progress):
    """Progress for the side pass (building the paragraph map): emits no progress events and prints no log, so the main pass's progress bar
    does not run again."""

    def __init__(self):
        super().__init__(jsonl=False)

    def log(self, message: object = "") -> None:
        pass


def map_pass(ctx: RunContext, pages: str | None) -> list[dict]:
    """Side pass that builds the paragraph map: reruns BabelDOC with debug to get the IL. Every answer comes from the proxy's translation
    memory (no LLM cost).

    Debug draws extra boxes and debug text on the output PDF, so this pass runs on a copy of the PDF with its own name and a temporary
    output folder: it does not touch the main output, and BabelDOC's working folder (named after the file) does not mix with other runs."""
    assert ctx.glossary is not None and ctx.state is not None
    state, opts = ctx.state, ctx.opts
    work = ctx.out_dir / ".map-work"
    stem = f"{ctx.name}.map-{uuid.uuid4().hex[:8]}"
    babel_dir = babeldoc_cache_dir() / stem
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    copy = work / f"{stem}.pdf"
    shutil.copyfile(ctx.source, copy)
    llm_before = state.stats["llm_items"]
    state.replay = True
    try:
        babeldoc_run(
            BabeldocPass(copy, work, ctx.flags, pages),
            ctx.settings,
            dataclasses.replace(opts, extra_args=[*opts.extra_args, "--debug"]),
            ctx.glossary,
            state,
            _QuietProgress(),
        )
        records = parmap.read_il_paragraphs(babel_dir, ctx.started_at)
        for src, out in parmap.tracking_pairs(
            babel_dir, ctx.started_at
        ):  # translations BabelDOC took from its cache never went through the proxy: add them so the memory is complete
            if state.memory.get(source_key(src)) is None:
                state.remember(src, out)
        state.memory.save()
    finally:
        state.replay = False
        shutil.rmtree(work, ignore_errors=True)
        shutil.rmtree(babel_dir, ignore_errors=True)
    ctx.result.paragraph_map_llm_items = state.stats["llm_items"] - llm_before
    return records


def _merge_rows(ctx: RunContext, records: list[dict]) -> list[dict]:
    """Adds the rows of contents pages, image pages and figure labels to BabelDOC's paragraphs, then their translations to the memory."""
    assert ctx.state is not None
    state, map_rows, pdf = ctx.state, ctx.map_rows, ctx.pdf
    toc = parmap.records_from_rows("toc", parmap.fix_rotation(map_rows.get("toc", []), "toc", pdf))
    records = parmap.merge_records(records, toc, {r["page"] for r in toc})  # contents pages were redrawn: rows replace BabelDOC paragraphs
    records += parmap.records_from_rows("image", parmap.fix_rotation(map_rows.get("image", []), "image", pdf))
    records += parmap.records_from_rows(
        "image", map_rows.get("figure", []), after=records
    )  # figure labels of text pages: the page is not rotated (find_figures skips rotated pages)
    records = parmap.unrotate_src_boxes(
        records, ctx.deskew, ctx.source
    )  # scanned pages were deskewed: the left-hand boxes must sit on the tilted original PDF the app shows
    for row in [
        *map_rows.get("toc", []),
        *map_rows.get("image", []),
        *map_rows.get("figure", []),
    ]:  # translations taken from the image-page cache never went through the proxy: add them so the memory is complete
        if state.memory.get(source_key(row["src_raw"])) is None and row["source_key"] == source_key(row["src_raw"]):
            state.remember(row["src_raw"], row["dst_raw"])
    state.memory.save()
    return records


def run(ctx: RunContext) -> list[dict]:
    """Writes `paragraphs.json` and returns its paragraphs. A failure in this step is only a warning (returns an empty list): a finished
    translation must not be spoiled by the map."""
    log, out_dir, result = ctx.progress.log, ctx.out_dir, ctx.result
    image_pages = ctx.image_pages
    text_pages = ctx.text_pages if image_pages else None  # dense image pages went to the OCR route: text pages are no longer split out
    map_start = time.monotonic()
    pages = ctx.opts.pages
    if image_pages and text_pages:
        from ...imagepage import pages_spec

        pages = pages_spec(text_pages)
    try:
        records: list[dict] = []
        if not image_pages or text_pages:  # all image pages means there is no BabelDOC IL
            log("== Bản đồ đoạn: chạy lượt phụ lấy IL của BabelDOC (không gọi LLM)")
            ctx.progress.progress("translate", 100.0, message="Dựng bản đồ đoạn")
            records = map_pass(ctx, pages)
        records = _merge_rows(ctx, records)
        records = retouch.run(ctx, records)  # edits the output PDFs: the map must carry the boxes of what is finally drawn
        path = parmap.write_map(out_dir, ctx.pdf.name, records, ctx.started_at)
        result.paragraph_map = str(path)
        result.paragraph_count = len(records)
        log(f"   {len(records)} đoạn -> {path}")
    except Exception as e:  # noqa: BLE001 - a map failure does not spoil the translation
        (out_dir / parmap.FILE_NAME).unlink(missing_ok=True)  # the previous run's map no longer matches the PDF just produced
        result.paragraph_map_error = str(e)
        log(f"   cảnh báo: không dựng được bản đồ đoạn: {e}")
        records = []
    ctx.timing["map_s"] = round(time.monotonic() - map_start, 1)
    return records
