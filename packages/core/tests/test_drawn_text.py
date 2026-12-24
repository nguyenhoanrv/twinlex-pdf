"""`drawn_text`: finds the box of each translated paragraph from the characters of the PDF."""

import time

import pymupdf
import pytest

from twinlex.drawn_text import PageText, Wanted


@pytest.fixture
def page():
    with pymupdf.open() as doc:
        yield doc.new_page(width=600, height=800)


def draw(page, x: float, top: float, *lines: str, size: float = 10) -> None:
    for i, line in enumerate(lines):
        page.insert_text((x, top + size + i * size * 1.4), line, fontsize=size, fontname="helv")


def near(rect: pymupdf.Rect | None, x0: float, y0: float, bottom: float) -> bool:
    return rect is not None and abs(rect.x0 - x0) < 1 and abs(rect.y0 - y0) < 1 and abs(rect.y1 - bottom) < 1


def test_wraps_the_drawn_lines_and_their_descenders(page):
    draw(page, 60, 100, "mot doan van", "hai dong gap")
    found = PageText(page).locate(Wanted(pymupdf.Rect(60, 100, 500, 300), ["mot doan van hai dong gap"], []))
    assert near(found, 60, 100, 100 + 14 + 10 + 2.5)  # baseline of the second line, plus what g and p need below it
    assert found.x1 < 140


def test_repeated_text_goes_to_the_nearest_source_box_once(page):
    for top in (100, 200, 300):
        draw(page, 60, top, "Bang 1")
    text = PageText(page)
    tops = [text.locate(Wanted(pymupdf.Rect(60, top, 200, top + 12), ["Bang 1"], [])).y0 for top in (300, 100, 200)]
    assert [round(t) for t in tops] == [300, 100, 200]
    assert text.locate(Wanted(pymupdf.Rect(60, 200, 200, 212), ["Bang 1"], [])) is None  # every occurrence is taken


def test_same_text_far_from_the_source_box_is_not_taken(page):
    draw(page, 60, 600, "Ket luan")
    assert PageText(page).locate(Wanted(pymupdf.Rect(60, 100, 200, 112), ["Ket luan"], [])) is None


def test_formula_between_texts_may_have_other_characters(page):
    draw(page, 60, 100, "voi x2+y la tong")
    assert near(PageText(page).locate(Wanted(pymupdf.Rect(60, 100, 300, 112), ["voi ", " la tong"], [3])), 60, 100, 112.5)


def test_formula_at_the_end_does_not_reach_into_the_next_paragraph(page):
    draw(page, 60, 100, "tong la x+y")
    draw(page, 60, 130, "doan sau")  # BabelDOC counted 9 characters in the formula, only 3 are drawn as text
    assert near(PageText(page).locate(Wanted(pymupdf.Rect(60, 100, 300, 113), ["tong la ", ""], [9])), 60, 100, 112.5)


def test_character_missing_from_the_font_does_not_lose_the_paragraph(page):
    draw(page, 60, 100, "cac buoc tiep theo", "phan con lai")
    found = PageText(page).locate(Wanted(pymupdf.Rect(60, 100, 300, 130), ["cac buoc tiep theo \u2623 phan con lai"], []))
    assert near(found, 60, 100, 126.5)


def test_text_with_regex_characters(page):
    draw(page, 60, 100, "f(x) = [a|b]* (1.5)")
    assert near(PageText(page).locate(Wanted(pymupdf.Rect(60, 100, 300, 112), ["f(x) = [a|b]* (1.5)"], [])), 60, 100, 112.5)


def test_many_formulas_between_short_texts_do_not_stall(page):
    for i in range(12):
        draw(page, 60, 100 + 14 * i, "a, b, c, d, a, b, c, d, a, b, c, d, a, b")
    text = PageText(page)
    started = time.monotonic()
    # 40 formulas, all but the last text present: trying every combination of gaps would take longer than the age of the universe
    assert text.locate(Wanted(pymupdf.Rect(60, 100, 500, 270), [","] * 40 + ["khong co"], [6] * 40)) is None
    assert text.locate(Wanted(pymupdf.Rect(60, 100, 500, 270), ["a", *[","] * 12], [6] * 12)) is not None
    assert time.monotonic() - started < 5
