"""Paragraph map (`paragraphs.json`): the paragraphs of the BabelDOC run, plus rows of contents pages, image pages and figure labels."""

import shutil
import time
from pathlib import Path

from ... import parmap
from ...babeldoc_tap import TAP_DIR
from ...memory import source_key
from ..context import RunContext
from . import retouch


def _body_paragraphs(ctx: RunContext) -> list[dict]:
    """The paragraphs BabelDOC translated, from what the translation run left in the tap folder and the PDF it wrote."""
    assert ctx.state is not None
    state, folder = ctx.state, ctx.out_dir / TAP_DIR
    [translated] = map(Path, ctx.result.outputs or [])
    records = parmap.read_paragraphs(folder, translated)
    for src, out in parmap.tracking_pairs(folder):
        # translations BabelDOC took from its cache never went through the proxy: add them so the memory is complete
        if state.memory.get(source_key(src)) is None:
            state.remember(src, out)
    state.memory.save()
    ctx.result.paragraph_map_llm_items = 0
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
    try:
        records: list[dict] = []
        if not image_pages or text_pages:  # all image pages means BabelDOC did not run
            log("== Bản đồ đoạn")
            ctx.progress.progress("translate", 100.0, message="Dựng bản đồ đoạn")
            records = _body_paragraphs(ctx)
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
    finally:
        shutil.rmtree(out_dir / TAP_DIR, ignore_errors=True)
    ctx.timing["map_s"] = round(time.monotonic() - map_start, 1)
    return records
