"""Downloads what a translation needs and the app does not carry (`downloads.py`), before anything is paid for: the OCR models, the layout
model, the Japanese fonts. Says nothing when the files are already there."""

import time

from ... import downloads
from ...babeldoc_fonts import ONLY_IN_JA_FONTS, japanese_fonts_present
from ...downloads import Package
from ...events import Progress, cancel_requested
from ..context import RunContext

STAGE = "prepare"


def _ensure(package: Package, progress: Progress) -> bool:
    """Downloads what is missing; whether anything was."""
    wanted = downloads.missing(package)
    if not wanted:
        return False
    message = f"Đang tải {package.what} ({downloads.megabytes(wanted)} MB, chỉ một lần)"
    progress.stage(STAGE, message)
    progress.log(f"== {message} vào {package.folder()}")
    last = -1

    def report(done: int, total: int) -> None:
        nonlocal last
        percent = 100 * done // total
        if percent > last:
            last = percent
            progress.progress(STAGE, percent, message=message)

    try:
        downloads.ensure(package, report, cancel_requested)  # the flag too: on Windows the interrupt can be lost in a native call
    except downloads.Cancelled:
        raise KeyboardInterrupt from None
    return True


def _ensure_during(ctx: RunContext, package: Package) -> None:
    """As `_ensure`, and keeps the time out of the run's: the app learns from it how long the next translation will take."""
    start = time.monotonic()
    downloaded = True  # also when it fails or is cancelled
    try:
        downloaded = _ensure(package, ctx.progress)
    finally:
        if downloaded:
            seconds = time.monotonic() - start
            ctx.run.download_s += seconds
            ctx.start += seconds


def before_detecting_language(progress: Progress) -> None:
    """The OCR models, before the run itself begins: the first pages of a scan are read to find its language."""
    if _ensure(downloads.OCR_MODELS, progress):
        progress.stage("ocr", "Nhận ngôn ngữ của bản scan")  # or the app would go on showing a finished download


def ocr_models(ctx: RunContext) -> None:
    _ensure_during(ctx, downloads.OCR_MODELS)


def before_reading_images(ctx: RunContext) -> None:
    """The OCR models when image pages, or the text inside figures, will be read by RapidOCR (no Apple Vision). The figures are read
    after the translation, but a missing model must stop the run now, not then."""
    from ...imagepage.vision import image_backend

    if image_backend() == "rapid" and (ctx.image_pages or ctx.opts.figure_labels):
        ocr_models(ctx)


def _needs_japanese_fonts(ctx: RunContext) -> bool:
    if ctx.opts.source_lang == "ja":
        return True
    if not downloads.missing(downloads.JAPANESE_FONTS):
        return False  # nothing to download, so no need to read the document
    import pypdfium2 as pdfium

    doc = pdfium.PdfDocument(str(ctx.source))
    pages = range(len(doc)) if ctx.selected is None else ctx.selected
    return any(ONLY_IN_JA_FONTS.search(doc[i].get_textpage().get_text_range()) for i in pages)


def before_layout(ctx: RunContext) -> None:
    """What BabelDOC needs, when a page goes through it."""
    if ctx.image_pages and not ctx.text_pages:
        return
    _ensure_during(ctx, downloads.LAYOUT_MODEL)
    # fonts that are there go into BabelDOC's table, so they must be intact even when this document does not need them
    if japanese_fonts_present() or _needs_japanese_fonts(ctx):
        _ensure_during(ctx, downloads.JAPANESE_FONTS)
