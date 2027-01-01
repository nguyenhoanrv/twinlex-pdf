"""Test bringing back the turned text BabelDOC drops (packages/core/src/twinlex/turned_text.py).

uv run pytest -q packages/core/tests/test_turned_text.py
"""

from pathlib import Path

import pikepdf
import pymupdf
import pytest

from twinlex.turned_text import is_dropped, restore_turned_text


@pytest.mark.parametrize(
    ("degrees", "dropped"),
    [(0, False), (90, False), (360, False), (-90, True), (270, True), (180, True), (45, True), (0.05, False), (2, True)],
)
def test_which_angles_are_dropped(degrees, dropped):
    assert is_dropped(degrees) is dropped


def page_with(content: str, **resources) -> pikepdf.Pdf:
    pdf = pikepdf.new()
    page = pdf.add_blank_page(page_size=(400, 300))
    font = pikepdf.Dictionary(Type=pikepdf.Name.Font, Subtype=pikepdf.Name.Type1, BaseFont=pikepdf.Name.Helvetica)
    page.Resources = pikepdf.Dictionary(Font=pikepdf.Dictionary(F1=font, F2=font))
    page.Contents = pdf.make_stream(content.encode())
    return pdf


LEVEL = "BT /F1 12 Tf 20 20 Td (level) Tj 0 -14 Td (next) ' ET "
DOWN = "q .5 g BT /F2 10 Tf 0 -1 1 0 380 250 Tm (down the margin) Tj ET Q "
UP = "BT /F1 10 Tf 0 1 -1 0 15 50 Tm (up the margin) Tj ET "


@pytest.fixture
def restored(tmp_path):
    """Restores the turned text of `source` in a page that says only "dịch", and returns the lines of that page."""

    def run(source: pikepdf.Pdf, translated: str = "BT /F1 12 Tf 20 20 Td (dich) Tj ET ") -> tuple[int, list[str]]:
        before, after = tmp_path / "a.pdf", tmp_path / "b.pdf"
        source.save(before)
        page_with(translated).save(after)
        changed = restore_turned_text(before, after)
        with pymupdf.open(str(after)) as doc:
            return changed, [line for line in str(doc[0].get_text()).splitlines() if line.strip()]

    return run


def test_only_the_dropped_text_comes_back(restored, tmp_path):
    assert restored(page_with("0 0 400 300 re f " + LEVEL + DOWN + UP)) == (1, ["dich", "down the margin"])
    with pymupdf.open(str(tmp_path / "a.pdf")) as a, pymupdf.open(str(tmp_path / "b.pdf")) as b:
        [was] = [s for s in a[0].get_texttrace() if s["dir"] == (0.0, 1.0)]
        [now] = [s for s in b[0].get_texttrace() if s["dir"] == (0.0, 1.0)]
        assert (now["bbox"], now["color"], now["size"]) == (was["bbox"], was["color"], was["size"])
        assert not b[0].get_drawings()


def test_the_angle_counts_every_matrix(restored):
    turned = "q .7071 .7071 -.7071 .7071 100 50 cm BT /F1 30 Tf 0 0 Td (DRAFT) Tj ET Q "
    back = "q 0 -1 1 0 0 300 cm BT /F1 10 Tf 0 1 -1 0 40 40 Tm (level after all) Tj ET Q "
    assert restored(page_with(LEVEL + turned + back)) == (1, ["dich", "DRAFT"])


def test_a_page_that_still_has_its_turned_text_is_left_alone(restored):
    assert restored(page_with(LEVEL + DOWN), translated=LEVEL + DOWN)[0] == 0


def test_invisible_text_stays_away(restored):
    assert restored(page_with(LEVEL + "BT 3 Tr /F1 10 Tf 0 -1 1 0 380 250 Tm (hidden) Tj ET "))[0] == 0


def watermark(hidden: bool) -> pikepdf.Pdf:
    pdf = page_with(LEVEL + "q 1 0 0 1 50 50 cm /Fm0 Do Q ")
    layer = pdf.make_indirect(pikepdf.Dictionary(Type=pikepdf.Name.OCG, Name="Watermark"))
    pdf.Root.OCProperties = pikepdf.Dictionary(OCGs=[layer], D=pikepdf.Dictionary(OFF=[layer] if hidden else []))
    form = pdf.make_stream(b"BT /F1 12 Tf 5 5 Td (level in a form) Tj ET BT /F1 30 Tf 1 1 -1 1 0 0 Tm (COPY) Tj ET")
    form.Type, form.Subtype, form.BBox, form.OC = pikepdf.Name.XObject, pikepdf.Name.Form, pikepdf.Array([-200, -200, 300, 300]), layer
    form.Resources = pdf.pages[0].Resources
    pdf.pages[0].Resources = pikepdf.Dictionary(Font=form.Resources.Font, XObject=pikepdf.Dictionary(Fm0=form))
    return pdf


def test_a_watermark_in_a_form(restored):
    assert restored(watermark(hidden=False)) == (1, ["dich", "COPY"])


def test_a_hidden_layer_stays_hidden(restored):
    assert restored(watermark(hidden=True))[0] == 0


def test_another_number_of_pages_is_left_alone(tmp_path: Path):
    source = page_with(DOWN)
    source.add_blank_page(page_size=(400, 300))
    source.save(tmp_path / "a.pdf")
    page_with(LEVEL).save(tmp_path / "b.pdf")
    assert restore_turned_text(tmp_path / "a.pdf", tmp_path / "b.pdf") == 0
