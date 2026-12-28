"""Separate translation path for image-only pages: Apple Vision (or RapidOCR) reads the text, each block is translated, then the
translation is redrawn onto the image with the original text erased.

  vision.py     picks the text-reading engine (Apple Vision, macOS only, or rapid.py) and builds a PDF with a hidden text layer for pass 0
  layout.py     merges lines into blocks, recognises containers and text style (font, weight, colour, size, alignment)
  translate.py  translates blocks through the existing Vietnamese layer (glossary, draft, review, gate), with a cache
  render.py     erases the original text, draws the translation, checks after drawing, writes the Vietnamese PDF

Outside macOS, or when the user picks `--image-mode babeldoc`, the pipeline uses the old path (OCRmyPDF with RapidOCR + BabelDOC).
The functions here are the orchestration that `pipeline.py` calls; each step is usable on its own (see
packages/core/tests/test_imagepage_*.py).
"""

import time
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from ..events import cancel_requested
from ..memory import source_key
from . import rotated
from .layout import debug_dir_for
from .render import OverlayWriter
from .translate import PageTranslator
from .vision import BACKEND_NAMES, Line, image_backend, image_only_pages, is_document_page, ocr_available, page_image, read_page

IMAGE_MODES = ("auto", "overlay", "babeldoc")

__all__ = ["IMAGE_MODES", "detect_pages", "pages_spec", "read_lines", "translate_and_render", "ocr_available", "backend_name"]


def detect_pages(pdf: Path, selected: list[int], counts: list[int], mode: str) -> list[int]:
    """The selected pages that take the redraw path (empty with `babeldoc`, or in `auto` mode when the machine has no text-reading
    engine)."""
    if mode == "babeldoc":
        return []
    if not ocr_available():
        if mode == "overlay":
            raise RuntimeError(
                "--image-mode overlay cần Apple Vision (macOS, pyobjc-framework-Vision) "
                "hoặc RapidOCR; dùng --image-mode babeldoc trên máy này"
            )
        return []
    chosen = set(selected)
    return [p for p in image_only_pages(pdf, counts) if p in chosen]


def backend_name() -> str:
    """Name of the image-page text-reading engine in use, for messages and the log."""
    return BACKEND_NAMES.get(image_backend() or "", "không có engine")


def pages_spec(pages: list[int]) -> str:
    """Page indices (from 0) → a pdf2zh_next `--pages` string such as "1,3,5-8"."""
    parts, start = [], 0
    while start < len(pages):
        end = start
        while end + 1 < len(pages) and pages[end + 1] == pages[end] + 1:
            end += 1
        parts.append(str(pages[start] + 1) if end == start else f"{pages[start] + 1}-{pages[end] + 1}")
        start = end + 1
    return ",".join(parts)


def read_lines(
    pdf: Path, pages: list[int], progress: Callable[[int, int], None] | None = None, languages: tuple[str, ...] = ("en-US",)
) -> tuple[dict[int, list[Line]], list[int]]:
    """Text lines read on each page, and the pages that are document pages dense with small text (book scans, papers).

    `languages`: recognition languages derived from the source language (`source_lang.vision_languages`). Only text and boxes are
    kept, not the images, so memory does not grow with the page count."""
    out: dict[int, list[Line]] = {}
    dense: list[int] = []
    for n, index in enumerate(pages, 1):
        if cancel_requested.is_set():
            raise KeyboardInterrupt
        scan = read_page(pdf, index, languages)
        out[index] = scan.lines
        if is_document_page(scan):
            dense.append(index)
        if progress:
            progress(n, len(pages))
    return out, dense


def translate_and_render(  # noqa: PLR0913 - interface that the pipeline calls (positional and keyword)
    pdf: Path,
    pages: list[int],
    lines: dict[int, list[Line]],
    translator: PageTranslator,
    writer: OverlayWriter,
    total_pages: int,
    parallel: int = 4,
    out_dir: Path | None = None,
    progress: Callable[[int, int], None] | None = None,
) -> dict:
    """For each image page: build blocks, translate, then draw onto `writer`. Pages within one batch are translated in parallel;
    drawing happens only on the main thread.

    Each batch keeps at most `parallel` pages (images and containers) in memory. Returns {"warnings", "untranslated", "unchanged",
    "render_s", "pages"}."""
    debug = debug_dir_for(out_dir) if out_dir else None
    report: dict = {"warnings": [], "untranslated": [], "unchanged": [], "render_s": 0.0, "pages": {}, "blocks": []}

    def prepare(scan, index: int):
        """Build blocks and translate in a worker thread. Does not touch PyMuPDF or pdfium (not thread-safe): page images are loaded on
        the main thread."""
        layout, labels, texts = rotated.split(scan, debug)
        return scan, layout, labels, texts, translator.translate_page(index, total_pages, texts)

    done = 0
    step = max(1, parallel)
    pool = ThreadPoolExecutor(max_workers=step)
    try:
        for start in range(0, len(pages), step):
            chunk = pages[start : start + step]
            futures = []
            for i in chunk:
                scan = page_image(pdf, i)
                scan.lines = lines[i]
                futures.append(pool.submit(prepare, scan, i))
            for index, fut in zip(chunk, futures):
                scan, layout, labels, texts, result = fut.result()
                if cancel_requested.is_set():
                    raise KeyboardInterrupt
                t = time.monotonic()
                page_report = rotated.render(scan, layout, labels, result.outputs, writer.doc[scan.index], writer.fonts)
                report["render_s"] += time.monotonic() - t
                _add_page(report, index, scan, texts, result, page_report)
                done += 1
                if progress:
                    progress(done, len(pages))
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
    report["render_s"] = round(report["render_s"], 1)
    return report


def _add_page(report: dict, index: int, scan, texts, result, page_report) -> None:
    """Add one drawn page's share (warnings, missed or unchanged blocks, blocks for the paragraph map, page stats) to `report`."""
    report["warnings"] += page_report.warnings
    blocks = {b.id: b for b in texts}
    report["untranslated"] += [{"page": index + 1, "text": blocks[k].text} for k in result.missing]
    report["unchanged"] += [{"page": index + 1, "text": blocks[k].text} for k in result.unchanged]
    report["blocks"] += [  # for the paragraph map: translated blocks, source text exactly as the proxy received it (`marked`)
        {
            "page": index,
            "box": list(b.bbox_pt),
            "page_w": scan.page_w,
            "page_h": scan.page_h,
            "src": b.text,
            "dst": result.outputs[b.id],
            "source_key": source_key(b.marked),
            "src_raw": b.marked,
            "dst_raw": result.outputs[b.id],
        }
        for b in texts
        if b.translate and b.id in result.outputs and b.id not in result.missing
    ]
    report["pages"][index + 1] = {
        "blocks": len(texts),
        "drawn": len(page_report.drawn),
        "min_scale": round(min((d.scale for d in page_report.drawn), default=1.0), 2),
        "cached": result.cached,
    }
