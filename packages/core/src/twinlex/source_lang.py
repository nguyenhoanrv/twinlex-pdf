"""Source language of the document: `en` or `ja` (the translation is always Vietnamese).

The core determines the language ONCE at the start of a translation (`resolve`, scans included) and then passes it on: BabelDOC's
`--lang-in`, the OCR code, the prompt, the glossary, the cache key. Detection uses the share of kana and kanji among the PDF's
letters, with no extra library; the app (TypeScript) computes the same rule from pdf.js text, with shared test cases in
`apps/desktop/src/translate/fixtures/source-lang-cases.json`.
"""

from __future__ import annotations

import dataclasses
from collections.abc import Callable
from pathlib import Path

import regex

SOURCE_LANGS = ("en", "ja")
CHOICES = ("auto", *SOURCE_LANGS)
DEFAULT = "en"
NAMES = {"en": "tiếng Anh", "ja": "tiếng Nhật"}

# OCR code (OCRmyPDF/RapidOCR) and Apple Vision recognition languages per source language: a single table
OCR_CODES = {"en": ("eng", ("en-US",)), "ja": ("jpn", ("ja-JP", "en-US"))}

MIN_LETTERS = 200  # below this many letters there is not enough evidence
SAMPLE_PAGES = 10
KANA_SHARE = 0.05  # kana / letters
CJK_SHARE = 0.20  # (kana + kanji) / letters
LETTER_RE = regex.compile(r"\p{L}")
LATIN_RE = regex.compile(r"\p{Script=Latin}")


class SourceLangError(RuntimeError):
    """The source language could not be determined; the message is meant for the user."""


@dataclasses.dataclass(frozen=True)
class Detection:
    lang: str | None  # "en", "ja"; None: not enough letters, or CJK text that is not Japanese
    letters: int
    ambiguous_cjk: bool = False  # many Han characters but almost no kana (Chinese or another language): cannot be translated by this path


SYSTEM_PROMPTS = {"en": "system-vi.txt", "ja": "system-vi.ja.txt"}


def system_prompt(lang: str) -> str:
    """System prompt for BabelDOC, contents pages and image pages by source language; an unknown value is an error, the English
    prompt is not used silently."""
    from . import resource_path

    try:
        name = SYSTEM_PROMPTS[lang]
    except KeyError:
        raise ValueError(f"không có prompt cho ngôn ngữ nguồn {lang!r} (có: {', '.join(SYSTEM_PROMPTS)})") from None
    return resource_path("prompts", name).read_text(encoding="utf-8")


def ocr_code(lang: str) -> str:
    return OCR_CODES[lang][0]


def vision_languages(lang: str) -> tuple[str, ...]:
    return OCR_CODES[lang][1]


def from_ocr_code(code: str) -> str:
    for lang, (c, _) in OCR_CODES.items():
        if c == code:
            return lang
    raise ValueError(f"mã OCR không hỗ trợ: {code!r} (chỉ {', '.join(c for c, _ in OCR_CODES.values())})")


def detection(text: str) -> Detection:
    """Count the kana, kanji and Latin letters of `text`. `ja` when kana >= 5% and kana + kanji >= 20% of the letters; `en` otherwise
    when Han characters are few."""
    from .cjk import HAN_RE, KANA_RE

    kana = len(KANA_RE.findall(text))
    kanji = len(HAN_RE.findall(text))
    latin = len(LATIN_RE.findall(text))
    letters = kana + kanji + latin
    if letters < MIN_LETTERS:
        return Detection(None, letters)
    if kana >= KANA_SHARE * letters and kana + kanji >= CJK_SHARE * letters:
        return Detection("ja", letters)
    if kana + kanji >= CJK_SHARE * letters:
        return Detection(None, letters, ambiguous_cjk=True)
    return Detection("en", letters)


def detect(text: str) -> str | None:
    """`"ja"`, `"en"` or None (under 200 letters, or many Han characters without kana)."""
    return detection(text).lang


def sample_indexes(total: int, pages: list[int] | None) -> list[int]:
    return list(range(total)) if pages is None else list(pages)


def detect_pdf(pdf: Path, pages: list[int] | None = None, min_chars: int = 50) -> Detection:
    """Detect the language from the text layer of the pages with text in the range `pages` (0-based indexes; None is the whole
    document), until 200 letters are collected or 10 pages are used."""
    import pypdfium2 as pdfium

    doc = pdfium.PdfDocument(str(pdf))
    chunks: list[str] = []
    used = 0
    for i in sample_indexes(len(doc), pages):
        text = doc[i].get_textpage().get_text_range()
        if len(text.strip()) < min_chars:
            continue
        chunks.append(text)
        used += 1
        if detection("\n".join(chunks)).letters >= MIN_LETTERS or used >= SAMPLE_PAGES:
            break
    return detection("\n".join(chunks))


def detect_scan(pdf: Path, pages: list[int] | None = None) -> Detection:
    """Detect the language of a scan: quick OCR of the first pages (keeping CJK text) until 200 letters are collected or 10 pages
    are used."""
    import numpy as np
    import pypdfium2 as pdfium

    from . import rapid_engine

    doc = pdfium.PdfDocument(str(pdf))
    engine = rapid_engine.get_engine(threads=None)
    chunks: list[str] = []
    for n, i in enumerate(sample_indexes(len(doc), pages)):
        if n >= SAMPLE_PAGES:
            break
        image = np.asarray(doc[i].render(scale=150 / 72).to_pil().convert("RGB"))[:, :, ::-1].copy()  # pyright: ignore[reportArgumentType] - pypdfium2 annotates scale as int; it takes any number; BGR for RapidOCR
        chunks.append("\n".join(t for t, *_ in rapid_engine.raw_lines(image, engine, lang="ja")))
        found = detection("\n".join(chunks))
        if found.letters >= MIN_LETTERS:
            return found
    return detection("\n".join(chunks))


def resolve(
    requested: str,
    pdf: Path,
    pages_spec: str | None = None,
    ocr: str = "auto",
    log=print,
    before_ocr: Callable[[], object] = lambda: None,
) -> tuple[str, str]:
    """Resolved source language: (`en` or `ja`, origin "chọn tay" (chosen by hand) or "tự nhận" (auto-detected)). `requested` is
    one of `CHOICES`.

    With a text layer: read the PDF's text. Image-only pages when there are not enough letters yet: quick OCR of those pages. Not
    enough evidence in a PDF with a text layer (too few letters): `en`, with a log line; in a scan: stop and ask for a manual
    choice, never guess silently. `before_ocr` is called before that OCR: the caller downloads the OCR models there."""
    if requested in SOURCE_LANGS:
        return requested, "chọn tay"
    if requested != "auto":
        raise SourceLangError(f"ngôn ngữ nguồn không hỗ trợ: {requested!r} (chọn một trong {', '.join(CHOICES)})")
    from .ocr import MIN_CHARS_PER_PAGE, chars_per_page
    from .pages import parse_pages

    counts = chars_per_page(pdf)
    pages = parse_pages(pages_spec, len(counts))
    indexes = sample_indexes(len(counts), pages)
    found = detect_pdf(pdf, pages) if any(counts[i] >= MIN_CHARS_PER_PAGE for i in indexes) else Detection(None, 0)
    scanned = False
    if found.lang is None and not found.ambiguous_cjk and ocr != "skip":
        image_only = [i for i in indexes if counts[i] < MIN_CHARS_PER_PAGE]
        if image_only:
            log("== Nhận ngôn ngữ nguồn: OCR nhanh các trang đầu của bản scan")
            scanned = True
            before_ocr()
            found = detect_scan(pdf, image_only)
    if found.lang:
        return found.lang, "tự nhận"
    if found.ambiguous_cjk:
        raise SourceLangError(
            "PDF có nhiều chữ Hán nhưng gần như không có kana: có thể là tiếng Trung "
            "hay ngôn ngữ khác, chưa hỗ trợ. Nếu đúng là tiếng Nhật, chọn --source-lang ja"
        )
    if scanned or not any(counts[i] >= MIN_CHARS_PER_PAGE for i in indexes):
        raise SourceLangError("không nhận ra ngôn ngữ nguồn của bản scan (quá ít chữ đọc được): hãy chọn --source-lang en hoặc ja")
    log(f"== Quá ít chữ để nhận ngôn ngữ nguồn ({found.letters} chữ): dùng {NAMES[DEFAULT]}")
    return DEFAULT, "mặc định"
