"""Test lifting the hidden text of a searchable scan above its picture (`buried_text_pages`, `text_on_top`).

uv run pytest -q packages/core/tests/test_buried_text.py
"""

import pikepdf
import pymupdf
import pytest

from twinlex.ocr import buried_text_pages, text_on_top

TEXT = "BT 3 Tr /F0 12 Tf 1 0 0 1 20 100 Tm (Scanned words) Tj ET"
IMAGE = "q 300 0 0 200 0 0 cm /Im0 Do Q"


@pytest.fixture
def scan(tmp_path):
    """A one-page PDF with a picture over the whole page and the given content stream."""

    def make(content: str, form: str = ""):
        path = tmp_path / "scan.pdf"
        with pikepdf.new() as pdf:
            picture = pdf.make_stream(
                b"\xff", Type=pikepdf.Name.XObject, Subtype=pikepdf.Name.Image, Width=1, Height=1,
                ColorSpace=pikepdf.Name.DeviceGray, BitsPerComponent=8,
            )  # fmt: skip
            font = pikepdf.Dictionary(Type=pikepdf.Name.Font, Subtype=pikepdf.Name.Type1, BaseFont=pikepdf.Name.Helvetica)
            fonts = pikepdf.Dictionary(F0=font)
            objects = pikepdf.Dictionary(Im0=picture)
            if form:
                objects.OCR = pdf.make_stream(
                    form.encode(), Type=pikepdf.Name.XObject, Subtype=pikepdf.Name.Form, BBox=[0, 0, 300, 200],
                    Resources=pikepdf.Dictionary(Font=fonts),
                )  # fmt: skip
            pdf.add_blank_page(page_size=(300, 200))
            page = pdf.pages[0]
            page.Resources = pikepdf.Dictionary(Font=fonts, XObject=objects)
            page.Contents = pdf.make_stream(content.encode())
            pdf.save(path)
        return path

    return make


@pytest.mark.parametrize(
    ("content", "form"),
    [
        (f"q /OCR Do Q {IMAGE}", TEXT),
        (f"{TEXT} {IMAGE}", ""),
        (f"q {TEXT} Q {IMAGE}", ""),
        (f"q {TEXT} {IMAGE} Q", ""),
        (f"1 0 0 1 0 0 cm {TEXT} {IMAGE}", ""),
    ],
    ids=["form", "page", "group", "wrapped", "matrix-first"],
)
def test_lift(scan, tmp_path, content, form):
    source, out = scan(content, form), tmp_path / "out.pdf"
    assert buried_text_pages(source, None) == [0]
    assert text_on_top(source, out, [0]) == 1
    assert buried_text_pages(out, None) == []
    with pymupdf.open(source) as before, pymupdf.open(out) as after:
        assert after[0].get_text("words") == before[0].get_text("words")
        assert after[0].get_pixmap().samples == before[0].get_pixmap().samples


def test_text_already_on_top(scan):
    assert buried_text_pages(scan(f"{IMAGE} {TEXT}"), None) == []


def test_visible_text_is_left_alone(scan):
    """A page that also draws visible text is no plain scan."""
    assert buried_text_pages(scan(f"{TEXT} {IMAGE} {TEXT.replace('3 Tr', '0 Tr')}"), None) == []


def test_small_picture_covers_nothing(scan):
    assert buried_text_pages(scan(f"{TEXT} {IMAGE.replace('300 0 0 200', '60 0 0 40')}"), None) == []


def test_only_the_asked_pages(scan):
    assert buried_text_pages(scan(f"{TEXT} {IMAGE}"), []) == []


def test_state_change_between_keeps_the_order(scan, tmp_path):
    """Drawing the picture first would also scale the text."""
    source, out = scan(f"{TEXT} 300 0 0 200 0 0 cm /Im0 Do"), tmp_path / "out.pdf"
    assert text_on_top(source, out, [0]) == 0
    assert buried_text_pages(out, None) == [0]
