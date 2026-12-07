"""Separate path for contents pages: BabelDOC merges the lines of a block into one paragraph and lays it out again as prose,
losing the columns for section number, entry title and page number. After BabelDOC finishes translating, we find the contents
pages in the source PDF (detect.py), translate each entry title separately through the existing Vietnamese layer (translate.py),
redraw them in the exact columns of the source page and swap them into the Vietnamese PDF (render.py). Only applies to
PDFs with a text layer; scanned PDFs take the OCR path and skip this step.
"""

import logging
from pathlib import Path

import pymupdf

from ..memory import source_key
from ..review import ProxyState
from .detect import NEIGHBOR_ENTRIES, TocPage, parse_page
from .render import apply_to_mono, build_pages
from .translate import split_prefix, translate_pages

log = logging.getLogger(__name__)


def find_toc_pages(pdf: Path, pages: list[int] | None = None, deskew: bool = False) -> list[TocPage]:
    """The contents pages of `pdf` (0-based page indexes; `pages` limits the scanned range, None is the whole document)."""
    with pymupdf.open(str(pdf)) as doc:
        indexes = [i for i in (pages if pages is not None else range(len(doc))) if 0 <= i < len(doc)]
        found = {i: t for i in indexes if (t := parse_page(doc[i], i, deskew=deskew))}
        for order in (indexes, indexes[::-1]):  # a page next to a contents page (usually the short last one) needs fewer entries
            for i in order:
                neighbor = (i - 1 if order is indexes else i + 1) in found
                if i not in found and neighbor and (t := parse_page(doc[i], i, NEIGHBOR_ENTRIES, deskew)):
                    found[i] = t
        return [found[i] for i in sorted(found)]


def _union(cells, toc: TocPage) -> list[float]:
    """Bounding box of the cells (straightened coordinates of a tilted scanned page are rotated back to page coordinates)."""
    xs, ys = [], []
    for c in cells:
        for x, y in ((c.x0, c.y0), (c.x1, c.y0), (c.x0, c.y1), (c.x1, c.y1)):
            px, py = toc.frame.to_page(x, y)
            xs.append(px)
            ys.append(py)
    return [min(xs), min(ys), max(xs), max(ys)]


def paragraph_rows(toc: TocPage) -> list[dict]:
    """Rows of a translated contents page for the paragraph map: the source text is the entry title (without its section
    number), as the proxy keys it."""
    rows = []
    for key, text in toc.keyed():
        dst = toc.texts.get(key)
        if not dst:
            continue
        if key[0] == "h":
            cells = [toc.headings[int(key[1:])].line]
        else:
            entry = toc.entries[int(key[1:])]
            cells = [c for c in (entry.number, *entry.lines, entry.page) if c is not None]
        prefix, name = split_prefix(text)
        rows.append(
            {
                "page": toc.index,
                "box": _union(cells, toc),
                "page_w": toc.width,
                "page_h": toc.height,
                "src": text,
                "dst": dst,
                "source_key": source_key(name),
                "src_raw": name,
                "dst_raw": dst[len(prefix) :] if dst.startswith(prefix) else dst,
            }
        )
    return rows


def retouch_contents(  # noqa: PLR0913 - positional interface that the pipeline and the tests call
    source: Path,
    outputs: list[Path],
    pages: list[int] | None,
    state: ProxyState,
    glossary: Path | None,
    system_prompt: str,
    progress_log=print,
    ocr: Path | None = None,
    workers: int = 1,
) -> dict:
    """Replace the contents pages in `outputs` (BabelDOC's Vietnamese PDFs) with the redrawn version. Return the report for
    result.json. `ocr`: the OCRed scanned PDF; text positions come from the OCR text layer, while the source text in the `source`
    image is painted over with the background and redrawn. `workers`: number of contents pages translated at once (one draft and
    review request per page)."""
    report: dict = {"pages": [], "skipped": [], "scanned": ocr is not None, "rows": []}
    tocs = find_toc_pages(ocr or source, pages, deskew=ocr is not None)
    translated = []
    for toc, ok in zip(tocs, translate_pages(tocs, state, glossary, system_prompt, workers)):
        if ok:
            translated.append(toc)
        else:
            report["skipped"].append(toc.index + 1)
            progress_log(f"   trang {toc.index + 1}: không dịch được tên mục, giữ bản BabelDOC")
    if not translated:
        return report
    _replace_pages(source, outputs, translated, progress_log, ocr)
    report["pages"] = [t.index + 1 for t in translated]
    report["rows"] = [row for t in translated for row in paragraph_rows(t)]
    return report


def _replace_pages(source: Path, outputs: list[Path], translated: list[TocPage], progress_log, ocr: Path | None) -> None:
    """Redraw the translated contents pages and swap them into each PDF in `outputs`."""
    with pymupdf.open(str(source)) as src:
        work = build_pages(src, translated, raster=ocr is not None)
        for path in outputs:
            with pymupdf.open(str(path)) as probe:
                if len(probe) != len(src):  # BabelDOC kept only some pages: the page mapping is unknown, leave it alone
                    progress_log(f"   {path.name}: số trang khác PDF gốc, bỏ qua bước mục lục")
                    continue
            apply_to_mono(path, work, translated)
