"""First steps of a translation: count pages, open the partial work, find image-only pages and read their text, OCR a scanned PDF, pick the
source PDF (`ctx.source`)."""

import time
from pathlib import Path

from ... import __version__, edits, source_lang as _lang
from ...config import Settings
from ...glossary import core_table, sha256_of
from ...ocr import MIN_CHARS_PER_PAGE, chars_per_page, is_scanned, ocr_pdf
from ...pages import parse_pages, to_spec
from ...resume import ResumeStore
from ..context import RunContext, TranslateOptions
from . import assets


def _resume_fingerprint(pdf: Path, out_dir: Path, settings: Settings, opts: TranslateOptions, total_pages: int) -> dict:
    """Everything that changes the translation of a paragraph or a glossary chunk: only partial work with the same fingerprint is reused."""
    selected = parse_pages(opts.pages, total_pages)
    return {
        "pdf_sha256": sha256_of(pdf),
        "pages": None if selected is None else to_spec(selected),
        "core_sha256": sha256_of(opts.core or core_table(opts.source_lang)),
        "glossary_sha256": sha256_of(opts.glossary),
        "book_glossary_sha256": sha256_of(opts.book_glossary),
        "user_glossary_sha256": sha256_of(out_dir / edits.USER_GLOSSARY_FILE),
        "model": settings.model,
        "review_model": settings.review_model if opts.review else None,
        "glossary_model": settings.glossary_model,
        "review": opts.review,
        "version": __version__,
        **(
            {"source_lang": opts.source_lang} if opts.source_lang != _lang.DEFAULT else {}
        ),  # no key = English: old partial work stays usable
    }


def count_pages(ctx: RunContext) -> list[int]:
    """Page count, selected pages and size of the run (into `ctx.run`); opens the previous run's partial work. Returns the character count
    of each page."""
    run, result = ctx.run, ctx.result
    counts = chars_per_page(ctx.pdf)
    total_pages = len(counts)
    ctx.total_pages = total_pages
    result.total_pages = total_pages
    result.image_mode = ctx.opts.image_mode
    result.timing = ctx.timing
    ctx.selected = selected = parse_pages(ctx.opts.pages, total_pages)
    run_pages = list(range(total_pages)) if selected is None else selected
    run.pages, run.page_count, run.chars = to_spec(run_pages), len(run_pages), sum(counts[i] for i in run_pages)
    resume = ResumeStore(run.home or ctx.out_dir, _resume_fingerprint(ctx.pdf, ctx.out_dir, ctx.settings, ctx.opts, total_pages))
    reused = resume.open(fresh=run.fresh)
    run.resume = resume
    if reused:
        ctx.progress.log(f"== Dùng lại {reused} đoạn đã dịch của lần chạy trước bị lỗi hoặc hủy ({resume.path.name})")
    if resume.earlier_models:
        result.models = resume.all_models()
        ctx.progress.log(f"   phần đó dịch bằng {', '.join(resume.earlier_models)}; phần còn thiếu dịch bằng {ctx.settings.model}")
    return counts


def find_image_pages(ctx: RunContext, counts: list[int]) -> None:
    """Image-only pages (`ctx.image_pages`) take the redraw route; only documents with low-text pages need checking (a document of all text
    pages goes straight down the old route)."""
    opts, selected = ctx.opts, ctx.selected
    if opts.image_mode != "babeldoc" and opts.ocr != "force" and any(c < MIN_CHARS_PER_PAGE for c in counts):
        from ...imagepage import detect_pages

        ctx.image_pages = detect_pages(ctx.pdf, list(range(ctx.total_pages)) if selected is None else selected, counts, opts.image_mode)
    elif opts.image_mode == "overlay":
        raise RuntimeError("--image-mode overlay: PDF này không có trang chỉ có ảnh (hoặc đang dùng --ocr force)")
    if opts.image_mode == "overlay" and not ctx.image_pages:
        raise RuntimeError("--image-mode overlay: các trang được chọn đều có lớp chữ, không có trang chỉ có ảnh để vẽ lại")


def read_image_pages(ctx: RunContext) -> bool:
    """Reads the text of image pages with the image engine. Returns True when they are text-dense document pages and must take the OCR +
    BabelDOC route."""
    if not ctx.image_pages:
        return False
    from ...imagepage import backend_name, read_lines
    from ...imagepage.vision import write_text_layer_pdf

    log, opts, result, image_pages = ctx.progress.log, ctx.opts, ctx.result, ctx.image_pages
    force_ocr = False
    ctx.text_pages = [p for p in (range(ctx.total_pages) if ctx.selected is None else ctx.selected) if p not in set(image_pages)]
    result.image_pages = [p + 1 for p in image_pages]
    vision_start = time.monotonic()
    ctx.progress.stage("ocr", f"Đọc chữ trong ảnh bằng {backend_name()}")
    log(f"== {len(image_pages)} trang chỉ có ảnh: đọc chữ bằng {backend_name()}")
    ctx.lines, dense = read_lines(ctx.pdf, image_pages, ctx.progress.callback("ocr"), _lang.vision_languages(opts.source_lang))
    ctx.timing["vision_s"] = round(time.monotonic() - vision_start, 1)
    if opts.image_mode == "auto" and len(dense) * 2 >= len(image_pages):
        # a scanned book or paper (small dense text, formulas): the BabelDOC route lays out better than the redraw route (the
        # redraw route lost on 3/4 such pages in the 2026-11-20 blind evaluation)
        log(
            f"== {len(dense)}/{len(image_pages)} trang ảnh là trang tài liệu dày "
            f"chữ: dùng đường OCR + BabelDOC (ép vẽ lại bằng --image-mode overlay)"
        )
        ctx.image_pages, ctx.lines = [], {}
        force_ocr = True  # image pages have no text layer: BabelDOC needs OCR although under 80% image pages is not deemed a scan
        result.discard("image_pages")
    if ctx.image_pages and opts.glossary is None:  # pass 0 reads text from the PDF: build a copy with the image engine's hidden text layer
        ctx.source = ctx.out_dir / f"{ctx.name}.vision.pdf"
        write_text_layer_pdf(ctx.pdf, ctx.lines, ctx.source, opts.source_lang)
        result.vision_layer = str(ctx.source)
    return force_ocr


def ocr_scan(ctx: RunContext, force_ocr: bool) -> None:
    """Scanned PDF (or text-dense image pages): RapidOCR OCR into `<name>.ocr.pdf`, the source PDF of the following steps."""
    opts = ctx.opts
    if ctx.image_pages or not (opts.ocr == "force" or force_ocr or (opts.ocr == "auto" and is_scanned(ctx.pdf))):
        return
    log = ctx.progress.log
    assets.ocr_models(ctx)
    source = ctx.out_dir / f"{ctx.name}.ocr.pdf"
    ctx.source = source
    ocr_start = time.monotonic()
    ctx.progress.stage("ocr", "OCR PDF scan (RapidOCR)")
    log(f"== PDF scan: OCR RapidOCR ({_lang.ocr_code(opts.source_lang)}) -> {source}")
    moved = ocr_pdf(ctx.pdf, source, lang=_lang.ocr_code(opts.source_lang), deskew=ctx.deskew)
    log(f"   lớp chữ đã đưa lên trên ảnh ở {moved} trang")
    # Turn it on directly: the auto flag (--auto-enable-ocr-workaround) does not recognise our OCRed PDF in BabelDOC 0.7, and the Vietnamese
    # text is drawn over the original text that is still there. We already decided above that this is a scan, so BabelDOC need not guess.
    ctx.flags += ["--ocr-workaround", "--enhance-compatibility"]
    ctx.result.ocr = str(source)
    ctx.timing["ocr_s"] = round(time.monotonic() - ocr_start, 1)
