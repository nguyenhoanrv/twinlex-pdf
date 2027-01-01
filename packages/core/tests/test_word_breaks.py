"""Test putting back together the words BabelDOC cuts at a line end (packages/core/src/twinlex/word_breaks.py).

uv run pytest -q packages/core/tests/test_word_breaks.py
"""

import json
from pathlib import Path

import pymupdf
import pytest

from twinlex import resource_path, word_breaks
from twinlex.babeldoc_tap import TRACKING_FILE
from twinlex.text_runs import Glyph, join_characters
from twinlex.word_breaks import rejoin_words, translations

NOTO = str(resource_path("data", "fonts", "NotoSerif-Regular.ttf"))
FONT = pymupdf.Font(fontfile=NOTO)
SIZE = 10.0


def drawn(text: str, x: float, y: float, between: str = "") -> str:
    """`text` as BabelDOC writes it: one string, or a text object for each character when something is drawn `between` them."""
    if not between:
        codes = "".join(f"{FONT.has_glyph(ord(c)):04X}" for c in text)
        return f"q 0 g\nBT /noto {SIZE} Tf 1 0 0 1 {x:.4f} {y} Tm <{codes}> Tj ET\nQ\n"
    out = "q 0 g\n"
    for c in text:
        out += f"BT /noto {SIZE} Tf 1 0 0 1 {x:.4f} {y} Tm <{FONT.has_glyph(ord(c)):04X}> Tj ET\n{between}"
        x += FONT.glyph_advance(ord(c)) * SIZE
    return out + "Q\n"


@pytest.fixture
def lines(tmp_path):
    """Draws blocks on a page, mends it with `text` as the translation, and returns each line with its left edge."""

    def mend(stream: str, text: str) -> list[tuple[int, str]]:
        doc = pymupdf.open()
        page = doc.new_page(width=300, height=200)
        page.insert_font(fontname="noto", fontfile=NOTO)
        page.insert_text((0, 0), " ")  # so that the page has a stream
        doc.update_stream(page.get_contents()[0], stream.encode())
        path = tmp_path / "book.pdf"
        doc.save(str(path))
        with pymupdf.open(stream=path.read_bytes(), filetype="pdf") as made:
            join_characters(path, lambda index, glyphs: rejoin_words(glyphs, made[index], text))
        found: dict[int, list[tuple]] = {}
        with pymupdf.open(str(path)) as made:
            for w in made[0].get_textpage().extractWORDS():
                found.setdefault(round(w[3]), []).append(w)
        return [(round(row[0][0]), " ".join(w[4] for w in row)) for _, row in sorted(found.items())]

    return mend


TEXT = "kinh nghiệm liên quan để tham gia"


def test_a_cut_word_is_whole_again_and_the_rest_starts_at_the_margin(lines):
    stream = drawn("kinh nghiệm liê", 20, 150) + drawn("n quan để tham gia", 20, 138)
    assert lines(stream, TEXT) == [(20, "kinh nghiệm liên"), (20, "quan để tham gia")]


def test_the_end_of_a_word_alone_on_the_last_line_moves_up(lines):
    assert lines(drawn("có liê", 20, 150) + drawn("n.", 20, 138), "có liên.") == [(20, "có liên.")]


def test_one_line_after_another(lines):
    stream = drawn("kinh nghiệ", 20, 150) + drawn("m liên qua", 20, 138) + drawn("n để tham gia", 20, 126)
    assert lines(stream, TEXT) == [(20, "kinh nghiệm"), (20, "liên quan"), (20, "để tham gia")]


def test_a_word_cut_after_its_first_letter_and_again(lines):
    """A narrow label: the first letter is alone on its line, and the next line is cut too."""
    stream = drawn("I", 20, 150) + drawn("nfor", 20, 138) + drawn("mation", 20, 126) + drawn("khác", 20, 114)
    assert lines(stream, "Information khác") == [(20, "Information"), (20, "khác")]


@pytest.mark.parametrize("text", ["kinh nghiệm liên quan", "kinh nghiệm khác"])
def test_a_break_between_words_stays(lines, text):
    """BabelDOC does not draw the space a line breaks at, so the page looks the same as with a cut word."""
    stream = drawn("kinh nghiệm", 20, 150) + drawn("liên quan", 20, 138)
    assert lines(stream, text) == [(20, "kinh nghiệm"), (20, "liên quan")]


def test_a_word_stays_cut_when_something_is_in_its_place(lines):
    stream = drawn("nghiệm liê", 20, 150) + drawn("n quan", 20, 138)
    x = 22 + FONT.text_length("nghiệm liê", fontsize=10)
    assert lines(stream + drawn("bảng", x, 150), TEXT)[1] == (20, "n quan")


def test_a_line_with_a_drawn_formula_stays(lines):
    stream = drawn("nghiệm liê", 20, 150) + drawn("n quan", 20, 138, between="0 0 m 5 0 l S ")
    assert lines(stream, TEXT)[1] == (20, "n quan")


def test_the_translations_are_plain_text(tmp_path: Path):
    page = {"paragraph": [{"output": "{v1}<style id='2'>Nhà tài  trợ</style>: cho phép"}]}
    (tmp_path / TRACKING_FILE).write_text(json.dumps({"page": [page], "cross_page": [], "cross_column": [page]}), encoding="utf-8")
    assert translations(tmp_path) == "\n".join(["\ufffcNhà tài trợ: cho phép"] * 2)


def test_japanese_lines_end_anywhere():
    """Text that stays Japanese has no spaces: "the rest of the word" would be the whole line."""
    glyphs = [
        Glyph(x, y, 10, b"jp", b"", 10, True, char=c, width=10)
        for x, y, c in [(20, 150, "混"), (30, 150, "在"), (20, 138, "し"), (30, 138, "て")]
    ]
    assert word_breaks._rejoin(glyphs, "混在して", 300) == 0
