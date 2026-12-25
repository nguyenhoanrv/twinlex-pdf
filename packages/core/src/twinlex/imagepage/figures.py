"""Text inside bitmap figures on pages that have a text layer: BabelDOC translates vector text in figures but cannot read text that
lives inside an image (architecture diagrams, chart axis labels, tables captured as images). This step runs after BabelDOC: it finds
large enough images on ordinary pages, OCRs the image area, translates the blocks through the existing Vietnamese layer, then erases
the original text and draws the translation onto that same area.

It reuses the image-page path as is: the `PageScan` of an image area has `origin` at the top-left corner of the box and `pt_per_px`
from the rendered image, so `layout.analyze`, `PageTranslator` and `render_page` need not know it is part of a page. Thresholds were
measured on Attention, BERT and the PLOS screen-time paper.
"""

from __future__ import annotations

import re
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from ..events import cancel_requested
from ..llm import stops_run
from ..memory import source_key
from .layout import analyze
from .render import Fonts, render_page
from .translate import PageTranslator
from .vision import Line, PageScan, image_only_pages, reading_order, recognize

MIN_SIDE_PT = 80  # an image whose short side is below this is a logo or an icon
MAX_LAYER_CHARS = 20  # more text-layer characters than this inside the image box: the figure has vector text, BabelDOC translated it
VERTICAL_RATIO = 1.5  # an OCR line taller than this many times its width is vertical text (rotated axis label): redrawn horizontally
#                       it would overflow the figure
MIN_BLOCK_LETTERS = 3  # a block with fewer letters is a symbol (error bars OCR reads as "H", "HO") or a stray character: kept as is
MIN_LETTER_LINES = 2  # at least this many lines with 2 or more letters are needed before a figure counts as having text
CODE_SYMBOLS = set('{}[]=;"<>')
CODE_LINE_SYMBOLS = 2  # a line with at least this many code symbols is a code line
CODE_SHARE = 0.5  # a figure with at least this share of code lines is code captured as an image (code stays as is, untranslated)
# Code without those symbols (SQL, shell, Python, HTTP, Redis) is told by how a line starts. Capitalized prose such as "Where to start" or
# "Update service" matches none of these, so diagram labels stay translatable.
CODE_START = re.compile(
    r"^\s*(?:(?:SELECT|FROM|WHERE|INSERT\s*INTO|UPDATE|DELETE\s*FROM|(?:CREATE|ALTER|DROP)\s*(?:TABLE|INDEX|VIEW|DATABASE)"
    r"|(?:(?:LEFT|RIGHT|INNER|OUTER|FULL|CROSS)\s*)?JOIN|GROUP\s*BY|ORDER\s*BY|HAVING|LIMIT|VALUES|UNION)\b"
    r"|(?:select\s.+\sfrom|insert\s+into|delete\s+from|update\s+\w+\s+set|create\s+table|(?:group|order)\s+by)\b"
    r"|where\s+[\w.]+\s*(?:[=<>]|like\b)|limit\s+\d+\s*$"
    r"|(?:sudo )?(?:git (?:clone|commit|push|pull|add|checkout|merge)|docker (?:run|build|pull|push|exec)"
    r"|kubectl (?:get|apply|describe|delete)|npm (?:install|run)|pip install|apt(?:-get)? install)\b|curl\s+(?:-|https?:)"
    r"|\$ |#include\b|def \w+\(|class \w+[(:]|from [\w.]+ import |import [\w.]+\s*$"
    r"|(?:if|for|while|elif)\s.*:\s*$|return\s+[\w.]+(?:\(.*\))?\s*$|(?:const|let|var)\s+\w+\s*="
    r"|[\w.\[\]]+\s*=\s*\w+[._]\w+\(.*\)"
    r"|(?:GET|POST|PUT|PATCH|DELETE|HEAD)\s+/|[A-Z][a-z]+(?:-[A-Z][a-z]+)+:\s|[A-Z]{3,}\s+\w+:\w+)"
)
# Too weak to keep a single block of a diagram: these only count towards a whole figure being code (YAML keys, column types, brackets)
CODE_HINT = re.compile(
    r"^\s*(?:(?:- )?[a-z_][\w-]*:(?:\s+\S+)?\s*$|- [\w.]+:[\w.]+\s*$|[)\]}]+[;,]?\s*$|.*[{;]\s*$"
    r"|[a-z_]+\s+(?:bigint|int|integer|varchar|char|timestamp|datetime|boolean|decimal)\b)"
)
CAPTION = re.compile(r"^\s*(?:Figure|Fig\.|Table|Listing|図|表)\s*\d")  # the caption of a code image is prose: still translated
DPI = 300
HINT = (
    "Each item is one text label inside a figure (diagram, chart axis, legend, or a table drawn as an image) on page {page} of {total} "
    "of a technical document. Translate it as a short label; keep symbols, units, variable names and proper names unchanged. "
    "Use ASCII punctuation. If an item is source code (even a single clause of an SQL query), a command or a data listing, "
    "return it unchanged."
)


@dataclass
class Figure:
    page: int  # page index, from 0
    box: tuple[float, float, float, float]  # image box in PDF points


def find_figures(pdf: Path, pages: list[int] | None = None) -> list[Figure]:
    """Large enough images without vector text on pages that have a text layer (image-only pages and rotated pages already have
    their own path or are not supported yet)."""
    import pymupdf

    skip = set(image_only_pages(pdf))
    found: list[Figure] = []
    with pymupdf.open(str(pdf)) as doc:
        indexes = [i for i in (pages if pages is not None else range(len(doc))) if 0 <= i < len(doc)]
        for i in indexes:
            page = doc[i]
            if i in skip or page.rotation:
                continue
            words = page.get_text("words")
            seen: set[tuple[float, ...]] = set()
            for info in page.get_image_info():
                box = pymupdf.Rect(info["bbox"]) & page.rect
                key = tuple(round(v, 1) for v in box)
                if box.is_empty or min(box.width, box.height) < MIN_SIDE_PT or key in seen:
                    continue
                seen.add(key)
                if sum(len(w[4]) for w in words if pymupdf.Rect(w[:4]).intersects(box)) > MAX_LAYER_CHARS:
                    continue
                found.append(Figure(i, (box.x0, box.y0, box.x1, box.y1)))
    return found


def figure_scan(pdf: Path, fig: Figure, languages: tuple[str, ...] = ("en-US",)) -> PageScan:
    """A 300 dpi image of the figure area (rendering content drawn over the image too) and its OCR lines with vertical text dropped."""
    import pymupdf

    with pymupdf.open(str(pdf)) as doc:
        page = doc[fig.page]
        box = pymupdf.Rect(fig.box)
        pix = page.get_pixmap(clip=box, dpi=DPI, alpha=False)
        rgb = np.frombuffer(pix.samples, np.uint8).reshape(pix.h, pix.w, pix.n)[:, :, :3]
        scan = PageScan(
            fig.page,
            np.ascontiguousarray(rgb[:, :, ::-1]),
            page.rect.width,
            page.rect.height,
            (box.x0, box.y0),
            (box.width / pix.w, box.height / pix.h),
        )
    for text, conf, b, words in recognize(scan.image, languages):
        if (b[3] - b[1]) > VERTICAL_RATIO * (b[2] - b[0]) and len(text.strip()) > 1:
            continue
        scan.lines.append(Line(text, conf, b, scan.to_pt(b), words))
    scan.lines = reading_order(scan.lines)
    return scan


def is_code(scan: PageScan) -> bool:
    """The figure is code captured as an image: at least `CODE_SHARE` of its lines, captions aside, look like code."""
    lines = [ln.text for ln in scan.lines if not CAPTION.match(ln.text)]
    code = sum(1 for t in lines if CODE_START.match(t) or CODE_HINT.match(t) or sum(c in CODE_SYMBOLS for c in t) >= CODE_LINE_SYMBOLS)
    return bool(lines) and code >= CODE_SHARE * len(lines)


def has_labels(scan: PageScan) -> bool:
    """The figure has text to translate: enough lines with letters and, when it is code captured as an image, a caption."""
    if sum(1 for ln in scan.lines if sum(c.isalpha() for c in ln.text) >= 2) < MIN_LETTER_LINES:
        return False
    return not is_code(scan) or any(CAPTION.match(ln.text) for ln in scan.lines)


def _keep_blocks(scan: PageScan, blocks: list) -> None:
    """Marks the blocks that stay as they are: symbols and code. In a code image only the caption is prose."""
    code = is_code(scan)
    for b in blocks:
        if sum(c.isalpha() for c in b.text) < MIN_BLOCK_LETTERS or (code and not CAPTION.match(b.text)) or CODE_START.match(b.text):
            b.translate = False


def ascii_punctuation(text: str) -> str:
    """Full-width punctuation (：，（） from Japanese sources) to ASCII: the label font lacks those glyphs and would draw boxes."""
    return "".join(chr(ord(c) - 0xFEE0) if 0xFF01 <= ord(c) <= 0xFF5E and not c.isalnum() else c for c in text)


def _same_layout(doc, src, index: int) -> bool:
    """Whether page `index` of a result PDF is the translation of page `index` of the original (same page count and width)."""
    return len(doc) == len(src) and abs(doc[index].rect.width - src[index].rect.width) < 1


def _save(doc, path: Path) -> None:
    import os

    try:
        doc.subset_fonts()
    except Exception:  # noqa: BLE001 - if subsetting fails the file is only larger
        pass
    tmp = path.with_name(path.name + ".tmp")
    try:
        doc.save(str(tmp), garbage=1, deflate=True)
        os.replace(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)


def translate_figures(  # noqa: PLR0913 - positional interface that the pipeline and the tests call
    pdf: Path,
    outputs: list[Path],
    figures: list[Figure],
    translator: PageTranslator,
    total_pages: int,
    languages: tuple[str, ...] = ("en-US",),
    log: Callable[[str], None] = print,
    progress: Callable[[int, int], None] = lambda done, total: None,
) -> dict:
    """OCR, translate, then redraw each figure into every PDF in `outputs`, finishing one
    figure before the next so only one 300 dpi image is held in memory. All PyMuPDF, pdfium and OCR calls run on the calling thread.

    A figure whose translation fails (provider error) is skipped and recorded in `failed`; the other figures are still drawn. A PDF whose
    page count differs from the original (BabelDOC kept only the translated pages) is not touched and is recorded in `skipped_outputs`.
    A file is rewritten, through a temporary file, only when some figure was drawn.
    Returns {"found", "drawn", "failed", "skipped_outputs", "warnings", "untranslated", "blocks"}; `blocks` are rows for the paragraph
    map."""
    import pymupdf

    report: dict = {
        "found": len(figures),
        "drawn": [],
        "failed": [],
        "skipped_outputs": [],
        "warnings": [],
        "untranslated": [],
        "blocks": [],
    }
    if not figures or not outputs:
        return report
    with pymupdf.open(str(pdf)) as src:
        docs = []
        try:
            for path in outputs:
                doc = pymupdf.open(str(path))
                if all(_same_layout(doc, src, f.page) for f in figures):
                    docs.append((path, doc, Fonts()))
                else:
                    doc.close()
                    report["skipped_outputs"].append(path.name)
                    log(f"   {path.name}: số trang khác PDF gốc, bỏ qua bước chữ trong hình")
            if not docs:
                return report
            for n_done, fig in enumerate(figures):
                if cancel_requested.is_set():
                    raise KeyboardInterrupt
                progress(n_done, len(figures))
                scan = figure_scan(pdf, fig, languages)
                if not has_labels(scan):
                    continue
                layout = analyze(scan)
                _keep_blocks(scan, layout.blocks)
                if not any(b.translate for b in layout.blocks):
                    continue
                try:
                    result = translator.translate_page(
                        fig.page, total_pages, layout.blocks, hint=HINT.format(page=fig.page + 1, total=total_pages)
                    )
                except RuntimeError as e:  # one failed figure does not lose the figures already translated (already paid for)
                    if stops_run(e):
                        raise
                    report["failed"].append({"page": fig.page + 1, "error": str(e)})
                    log(f"   bỏ qua một hình ở trang {fig.page + 1}: {e}")
                    continue
                result.outputs = {k: ascii_punctuation(v) for k, v in result.outputs.items()}
                for n, (_path, doc, fonts) in enumerate(docs):
                    drawn = render_page(scan, layout, result.outputs, doc[fig.page], fonts)
                    if n == 0:  # same layout in every file: warnings are recorded once
                        report["warnings"] += drawn.warnings
                report["drawn"].append({"page": fig.page + 1, "box": [round(v, 1) for v in fig.box]})
                blocks = {b.id: b for b in layout.blocks}
                report["untranslated"] += [{"page": fig.page + 1, "text": blocks[k].text} for k in result.missing]
                report["blocks"] += [
                    {
                        "page": fig.page,
                        "box": list(b.bbox_pt),
                        "page_w": scan.page_w,
                        "page_h": scan.page_h,
                        "src": b.text,
                        "dst": result.outputs[b.id],
                        "source_key": source_key(b.marked),
                        "src_raw": b.marked,
                        "dst_raw": result.outputs[b.id],
                    }
                    for b in layout.blocks
                    if b.translate and b.id in result.outputs and b.id not in result.missing
                ]
            if report["drawn"]:
                for path, doc, _fonts in docs:
                    _save(doc, path)
        finally:
            for _path, doc, _fonts in docs:
                if not doc.is_closed:
                    doc.close()
    return report
