"""Read the text of image-only pages: Apple Vision (macOS, through pyobjc) or RapidOCR (`rapid.py`, every platform).

An "image-only" page has almost no text layer while images cover nearly all of its area (slides exported as images, photos,
scanned pages). Each page yields a `PageScan`: the page image (BGR), the pixel → PDF point transform and the text lines Vision read.
Coordinates always have their origin at the top-left with the y axis pointing down (like PyMuPDF), to match the image.
"""

import os
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import cast

import numpy as np

from .. import resource_path
from ..ocr import MIN_CHARS_PER_PAGE, chars_per_page
from ..tilted_box import TiltedBox, with_quad

MIN_IMAGE_COVERAGE = 0.6  # images must cover at least this share of the page area
FULL_PAGE_IMAGE = 0.95  # a single image covering this much is taken as is instead of rendering the page
RENDER_DPI = 300
MAX_RENDER_SIDE = 6000  # px, so large-format pages do not eat memory

_WORD = re.compile(r"\S+")


@dataclass
class Word:
    text: str
    bbox_px: tuple[float, float, float, float]


@dataclass
class Line:
    text: str
    conf: float
    bbox_px: tuple[float, float, float, float]  # x0, y0, x1, y1 on the image
    bbox_pt: tuple[float, float, float, float]  # the same box in PDF points
    words: list[Word] = field(default_factory=list)


@dataclass
class PageScan:
    index: int
    image: np.ndarray  # BGR, uint8
    page_w: float  # PDF points
    page_h: float
    origin: tuple[float, float]  # PDF point of pixel (0, 0)
    pt_per_px: tuple[float, float]
    lines: list[Line] = field(default_factory=list)

    def to_pt(self, box: tuple[float, float, float, float]) -> tuple[float, float, float, float]:
        (ox, oy), (sx, sy) = self.origin, self.pt_per_px
        return (ox + box[0] * sx, oy + box[1] * sy, ox + box[2] * sx, oy + box[3] * sy)


DENSE_LINE_HEIGHT = 0.02  # median line height / page height below this (with enough lines) is a document page dense with small text
DENSE_MIN_LINES = {
    "vision": 20,
    "rapid": 40,
}  # RapidOCR shrinks line boxes more and splits lines more densely than Vision, so text-heavy slides reach 34 lines


def is_document_page(scan: "PageScan") -> bool:
    """A scanned page of a book or paper (many small text lines), as opposed to a slide or photo (few lines, large text).

    Measured on 13 sample pages and the whole 200-image set (`spike/ocr-scan/measure-dense.py`, now only in git history):
    with Vision, scanned pages have a median line of 1.2 to 1.5% of the page height and 46 to 53 lines, slides 2.7 to 5%.
    With RapidOCR scanned pages have 50 to 150 lines (median line up to 1.94%) while slides have at most 34 lines (one slide
    has a median line of 1.64%), so Vision's 20-line threshold misclassifies slides; 40 lines separates both groups."""
    if len(scan.lines) < DENSE_MIN_LINES.get(image_backend() or "vision", DENSE_MIN_LINES["vision"]):
        return False
    height = scan.image.shape[0]
    return float(np.median([(ln.bbox_px[3] - ln.bbox_px[1]) / height for ln in scan.lines])) < DENSE_LINE_HEIGHT


def vision_available() -> bool:
    """True when Apple Vision can run: macOS with pyobjc-framework-Vision."""
    if sys.platform != "darwin":
        return False
    try:
        import Vision  # noqa: F401  # pyright: ignore[reportMissingImports] - pyobjc-framework-vision is a macOS-only dependency
    except ImportError:
        return False
    return hasattr(Vision, "VNRecognizeTextRequest")


def rapid_available() -> bool:
    """True when the RapidOCR libraries are installed (the models are downloaded on first use, see downloads.py)."""
    try:
        import onnxruntime  # noqa: F401
        import rapidocr  # noqa: F401
        import regex  # noqa: F401
    except ImportError:
        return False
    return True


IMAGE_OCR_ENV = "TWINLEX_IMAGE_OCR"
BACKEND_NAMES = {"vision": "Apple Vision", "rapid": "RapidOCR"}


def image_backend() -> str | None:
    """Image-page text-reading engine: "vision" or "rapid", None if neither can run.

    Defaults to Apple Vision when present (macOS), RapidOCR elsewhere. `TWINLEX_IMAGE_OCR=vision|rapid` forces one of them (to
    try RapidOCR right on a Mac); a forced engine that cannot run returns None rather than silently switching to the other. Any other
    value is an error."""
    forced = os.environ.get(IMAGE_OCR_ENV, "").strip().lower()
    if forced and forced not in BACKEND_NAMES:
        raise ValueError(f"{IMAGE_OCR_ENV}={forced!r}: chỉ nhận vision hoặc rapid")
    available = {"vision": vision_available, "rapid": rapid_available}
    if forced:
        return forced if available[forced]() else None
    return next((name for name, ok in available.items() if ok()), None)


def ocr_available() -> bool:
    return image_backend() is not None


def _coverage(page) -> float:
    """Share of the page area covered by images (union of the image boxes, measured on a coarse grid)."""
    import pymupdf

    rect = page.rect
    n = 100
    grid = np.zeros((n, n), bool)
    for info in page.get_image_info():
        box = pymupdf.Rect(info["bbox"]) & rect
        if box.is_empty:
            continue
        x0, x1 = int((box.x0 - rect.x0) / rect.width * n), int(np.ceil((box.x1 - rect.x0) / rect.width * n))
        y0, y1 = int((box.y0 - rect.y0) / rect.height * n), int(np.ceil((box.y1 - rect.y0) / rect.height * n))
        grid[y0:y1, x0:x1] = True
    return float(grid.mean())


def image_only_pages(pdf: Path, counts: list[int] | None = None) -> list[int]:
    """Indices of image-only pages: under 50 text-layer characters and images covering at least 60% of the area. Per page, unlike
    `is_scanned`, which judges the whole document.

    `counts` is the per-page text-layer character count if already measured (`ocr.chars_per_page`)."""
    import pymupdf

    counts = counts if counts is not None else chars_per_page(pdf)
    with pymupdf.open(str(pdf)) as doc:
        # rotated pages (/Rotate) are not supported yet: PyMuPDF's text and image insertion coordinates do not follow the visible
        # orientation, so the old path handles them
        return [
            i
            for i, page in enumerate(doc)  # pyright: ignore[reportArgumentType] - pymupdf.Document iterates its pages (no __iter__ in its annotations)
            if i < len(counts) and counts[i] < MIN_CHARS_PER_PAGE and not page.rotation and _coverage(page) >= MIN_IMAGE_COVERAGE
        ]


def _pixmap_to_bgr(pix) -> np.ndarray:
    import cv2
    import pymupdf

    if pix.colorspace is None or pix.colorspace.n != 3:
        pix = pymupdf.Pixmap(pymupdf.csRGB, pix)
    if pix.alpha:
        pix = pymupdf.Pixmap(pix, 0)
    rgb = np.frombuffer(pix.samples, np.uint8).reshape(pix.h, pix.w, 3)
    return cv2.cvtColor(rgb, cv2.COLOR_RGB2BGR)


def _single_full_image(doc, page):
    """(xref, bbox) when the page is exactly one upright image covering the page with no transparency mask; otherwise None."""
    import pymupdf

    if page.rotation:
        return None
    infos = page.get_image_info(xrefs=True)
    big = [i for i in infos if (pymupdf.Rect(i["bbox"]) & page.rect).get_area() >= FULL_PAGE_IMAGE * page.rect.get_area()]
    if len(infos) != 1 or len(big) != 1:
        return None
    info = big[0]
    a, b, c, d = info["transform"][:4]
    if a <= 0 or d <= 0 or abs(b) > 1e-3 * a or abs(c) > 1e-3 * d or info.get("has-mask") or not info.get("xref"):
        return None
    return info["xref"], pymupdf.Rect(info["bbox"])


def page_image(pdf: Path, index: int) -> PageScan:
    """A page's image: the original image (true resolution) if the page is one full-page image, otherwise a 300 dpi render."""
    import pymupdf

    with pymupdf.open(str(pdf)) as doc:
        page = doc[index]
        w, h = page.rect.width, page.rect.height
        full = _single_full_image(doc, page)
        if full:
            xref, bbox = full
            img = _pixmap_to_bgr(pymupdf.Pixmap(doc, xref))
            return PageScan(index, img, w, h, (bbox.x0, bbox.y0), (bbox.width / img.shape[1], bbox.height / img.shape[0]))
    import pypdfium2 as pdfium

    scale = min(RENDER_DPI / 72, MAX_RENDER_SIDE / max(w, h))
    pdoc = pdfium.PdfDocument(str(pdf))
    try:
        img = np.ascontiguousarray(pdoc[index].render(scale=scale).to_numpy()[:, :, :3])  # pyright: ignore[reportArgumentType] - pypdfium2 annotates scale as int; it takes any number; BGR by pypdfium2's default
    finally:
        pdoc.close()
    return PageScan(index, img, w, h, (0.0, 0.0), (w / img.shape[1], h / img.shape[0]))


def _utf16_range(text: str, start: int, end: int) -> tuple[int, int]:
    """NSRange counts UTF-16 units, which differ from Python indices when the string has characters outside the BMP."""
    lo = len(text[:start].encode("utf-16-le")) // 2
    return lo, len(text[start:end].encode("utf-16-le")) // 2


def _rect_px(obs, width: int, height: int) -> tuple[float, float, float, float]:
    """Normalised CGRect (bottom-left origin) → pixel box (top-left origin)."""
    r = obs.boundingBox()
    x0, y0 = r.origin.x * width, (1.0 - r.origin.y - r.size.height) * height
    return (x0, y0, x0 + r.size.width * width, y0 + r.size.height * height)


def recognize(
    image: np.ndarray, languages: tuple[str, ...] = ("en-US",)
) -> list[tuple[str, float, tuple[float, float, float, float], list[Word]]]:
    """Read the text of a BGR image with the `image_backend()` engine. Returns (text, confidence, px box, words) in engine order."""
    backend = image_backend()
    if backend is None:
        raise RuntimeError("không có engine đọc chữ trang ảnh (cần Apple Vision trên macOS hoặc RapidOCR)")
    if backend == "rapid":
        from .rapid import recognize as recognize_rapid

        return recognize_rapid(image, languages)
    return _recognize_vision(image, languages)


RETRY_SCALE = 1.5  # re-read an enlarged image: one full-page Vision pass sometimes misses small text lines that the enlarged image finds
RETRY_REPLACE_BELOW = 0.6  # a first-pass line below this confidence is replaced by the second-pass line if that one is more confident


def _overlap_share(a: tuple[float, float, float, float], b: tuple[float, float, float, float]) -> float:
    """Share of box `a`'s area that lies inside box `b`."""
    w = min(a[2], b[2]) - max(a[0], b[0])
    h = min(a[3], b[3]) - max(a[1], b[1])
    area = max(1e-9, (a[2] - a[0]) * (a[3] - a[1]))
    return max(0.0, w) * max(0.0, h) / area


def _recognize_vision(
    image: np.ndarray, languages: tuple[str, ...]
) -> list[tuple[str, float, tuple[float, float, float, float], list[Word]]]:
    """Read the whole page, then re-read an enlarged image to add lines the first pass missed and replace poorly read (low-confidence)
    lines."""
    import cv2

    lines = _vision_pass(image, languages)
    big = cv2.resize(image, None, fx=RETRY_SCALE, fy=RETRY_SCALE, interpolation=cv2.INTER_CUBIC)
    back = 1.0 / RETRY_SCALE
    for text, conf, box, words in _vision_pass(big, languages):
        scaled = cast(tuple[float, float, float, float], tuple(v * back for v in box))
        box = TiltedBox(scaled, [(x * back, y * back) for x, y in box.quad]) if isinstance(box, TiltedBox) else scaled
        words = [Word(w.text, cast(tuple[float, float, float, float], tuple(v * back for v in w.bbox_px))) for w in words]
        hits = [i for i, line in enumerate(lines) if _overlap_share(box, line[2]) > 0.3 or _overlap_share(line[2], box) > 0.3]
        if not hits:
            lines.append((text, conf, box, words))
        elif len(hits) == 1 and lines[hits[0]][1] < RETRY_REPLACE_BELOW and conf > lines[hits[0]][1]:
            lines[hits[0]] = (text, conf, box, words)
    return lines


def _vision_pass(image: np.ndarray, languages: tuple[str, ...]) -> list[tuple[str, float, tuple[float, float, float, float], list[Word]]]:
    import cv2
    import Foundation  # pyright: ignore[reportMissingImports] - pyobjc-framework-vision is a macOS-only dependency
    import objc  # pyright: ignore[reportMissingImports] - pyobjc-framework-vision is a macOS-only dependency
    import Vision  # pyright: ignore[reportMissingImports] - pyobjc-framework-vision is a macOS-only dependency

    height, width = image.shape[:2]
    ok, png = cv2.imencode(".png", image)
    if not ok:
        raise RuntimeError("không mã hoá được ảnh trang để gửi cho Vision")
    out = []
    with objc.autorelease_pool():
        request = Vision.VNRecognizeTextRequest.alloc().init()  # pyright: ignore[reportAttributeAccessIssue] - pyobjc builds the Vision module at runtime
        request.setRecognitionLevel_(Vision.VNRequestTextRecognitionLevelAccurate)  # pyright: ignore[reportAttributeAccessIssue] - pyobjc builds the Vision module at runtime
        request.setUsesLanguageCorrection_(True)
        request.setRecognitionLanguages_(list(languages))
        data = Foundation.NSData.dataWithBytes_length_(png.tobytes(), len(png))  # pyright: ignore[reportAttributeAccessIssue] - pyobjc builds the Foundation module at runtime
        handler = Vision.VNImageRequestHandler.alloc().initWithData_options_(data, None)  # pyright: ignore[reportAttributeAccessIssue] - pyobjc builds the Vision module at runtime
        ok, error = handler.performRequests_error_([request], None)
        if not ok:
            raise RuntimeError(f"Vision lỗi: {error}")
        for obs in request.results() or []:
            candidates = obs.topCandidates_(1)
            if not candidates:
                continue
            cand = candidates[0]
            text = str(cand.string())
            if not text.strip():
                continue
            corners = [obs.topLeft(), obs.topRight(), obs.bottomRight(), obs.bottomLeft()]
            quad = [(c.x * width, (1.0 - c.y) * height) for c in corners]
            line_box = with_quad(_rect_px(obs, width, height), quad)
            words = []
            for m in _WORD.finditer(text):
                lo, length = _utf16_range(text, m.start(), m.end())
                try:
                    word_obs, _ = cand.boundingBoxForRange_error_(Foundation.NSMakeRange(lo, length), None)  # pyright: ignore[reportAttributeAccessIssue] - pyobjc builds the Foundation module at runtime
                    box = _rect_px(word_obs, width, height) if word_obs is not None else None
                except Exception:  # noqa: BLE001 - Vision does not always give word boxes; later stages tolerate their absence
                    box = None
                if box is None:  # split the line box in proportion to character counts
                    span = (line_box[2] - line_box[0]) / max(1, len(text))
                    box = (line_box[0] + m.start() * span, line_box[1], line_box[0] + m.end() * span, line_box[3])
                words.append(Word(m.group(0), box))
            out.append((text, float(cand.confidence()), line_box, words))
    return out


def reading_order(lines: list[Line]) -> list[Line]:
    """Top to bottom, left to right. Lines in the same row (vertical centres less than half the smaller line height apart) sort by x.
    Rows are not grouped by dividing y by the line height: two adjacent lines whose boxes overlap by a few pixels would swap order."""
    rows: list[list[Line]] = []
    for line in sorted(lines, key=lambda ln: (ln.bbox_px[1] + ln.bbox_px[3]) / 2):
        cy = (line.bbox_px[1] + line.bbox_px[3]) / 2
        if rows:
            last = rows[-1][-1]
            last_cy = (last.bbox_px[1] + last.bbox_px[3]) / 2
            if abs(cy - last_cy) < 0.5 * min(line.bbox_px[3] - line.bbox_px[1], last.bbox_px[3] - last.bbox_px[1]):
                rows[-1].append(line)
                continue
        rows.append([line])
    return [ln for row in rows for ln in sorted(row, key=lambda ln: ln.bbox_px[0])]


def read_page(pdf: Path, index: int, languages: tuple[str, ...] = ("en-US",)) -> PageScan:
    """The page image and the text lines Vision read, ordered top to bottom, left to right."""
    scan = page_image(pdf, index)
    for text, conf, box, words in recognize(scan.image, languages):
        scan.lines.append(Line(text, conf, box, scan.to_pt(box), words))
    scan.lines = reading_order(scan.lines)
    return scan


def layer_font(source_lang: str = "en") -> Path:
    """Font of the hidden text layer. English: the bundled NotoSans. Japanese: BabelDOC's font with kana and kanji (GoNotoKurrent),
    because NotoSans lacks them and Japanese text turns into NUL, so pass 0 reads empty strings."""
    if source_lang == "en":
        return resource_path("data", "fonts", "NotoSans-Regular.ttf")
    from babeldoc.assets.assets import get_font_and_metadata

    path, _ = get_font_and_metadata("GoNotoKurrent-Regular.ttf")  # pyright: ignore[reportGeneralTypeIssues] - BabelDOC returns the font it downloads (or raises), annotated as optional
    return Path(path)


def write_text_layer_pdf(src: Path, lines_by_page: dict[int, list[Line]], dst: Path, source_lang: str = "en") -> None:
    """The original PDF plus a hidden text layer (render mode 3) placed exactly in each line's box.

    This layer is the input of pass 0 (`extract_glossary` reads text from the PDF) and debugging evidence: selecting text in a
    viewer shows what Vision read and where. The font size is chosen so the text fits the line box width.
    """
    import pymupdf

    font_file = layer_font(source_lang)
    measure = pymupdf.Font(fontfile=str(font_file))
    with pymupdf.open(str(src)) as doc:
        for index, lines in lines_by_page.items():
            page = doc[index]
            page.insert_font(fontname="Layer", fontfile=str(font_file))
            for line in lines:
                x0, y0, x1, y1 = line.bbox_pt
                text = line.text
                width = max(1.0, measure.text_length(text, fontsize=1.0))  # pyright: ignore[reportArgumentType] - pymupdf annotates fontsize as int; it takes any number
                size = min(max((x1 - x0) / width, 0.6 * (y1 - y0)), 1.1 * (y1 - y0))
                page.insert_text((x0, y1 - 0.2 * size), text, fontsize=size, fontname="Layer", render_mode=3)
        try:
            doc.subset_fonts()
        except Exception:  # noqa: BLE001 - if subsetting fails the file is only larger
            pass
        doc.save(str(dst), garbage=3, deflate=True)
