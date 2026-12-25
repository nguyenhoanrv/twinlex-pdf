"""Test joining the characters BabelDOC draws one by one (packages/core/src/twinlex/text_runs.py).

uv run pytest -q packages/core/tests/test_text_runs.py
"""

from pathlib import Path

import pikepdf
import pymupdf
import pytest

from twinlex import resource_path
from twinlex.text_runs import _widths_of, join_characters, join_stream

NOTO = str(resource_path("data", "fonts", "NotoSerif-Regular.ttf"))
TEXT = "Dịch từng dòng: AV To (1)\\"
OTHER = "Dòng thứ hai"
SIMPLE = "e.g. (AV) \\"


def block(font: str, size: float, x: float, y: float, operand: str, color: str = "0 g 0 G") -> str:
    return f"q {color} BT/{font} {size} Tf {x:.6f} {y} TD {operand}Tj ET Q "


def characters(font: pymupdf.Font, name: str, text: str, x: float, y: float, size: float, color: str = "0 g 0 G") -> str:
    """`text` as BabelDOC writes it: a block for each character. `noto` is a CID font (glyph numbers), `helv` a simple one."""
    out = ""
    for c in text:
        operand = f"<{font.has_glyph(ord(c)):04x}>" if name == "noto" else {"(": r"(\()", ")": r"(\))", "\\": r"(\\)"}.get(c, f"({c})")
        out += block(name, size, x, y, operand, color)
        x += font.glyph_advance(ord(c)) * size
    return out


@pytest.fixture
def pdf(tmp_path) -> Path:
    doc = pymupdf.open()
    page = doc.new_page(width=400, height=200)
    page.insert_font(fontname="noto", fontfile=NOTO)
    page.insert_font(fontname="helv")
    noto, helv = pymupdf.Font(fontfile=NOTO), pymupdf.Font("helv")
    stream = (
        "0.9 g 10 10 50 50 re f "
        + characters(noto, "noto", TEXT, 20, 150, 9.272735)
        + characters(noto, "noto", OTHER, 20, 138.25, 9.272735)
        + characters(noto, "noto", "xanh", 200, 138.25, 9.272735, "0 0 .5 rg 0 0 .5 RG")
        + "1 0 0 RG 20 100 m 200 100 l S "
        + characters(helv, "helv", SIMPLE, 20, 110, 12)
    )
    page.insert_text((300, 20), "x", fontname="helv")
    doc.update_stream(page.get_contents()[0], stream.encode("latin-1"))
    path = tmp_path / "book.vi.mono.pdf"
    doc.save(str(path))
    return path


def drawn(path: Path) -> list[tuple[int, float, float, tuple]]:
    """Every character in drawing order: code, position and color."""
    with pymupdf.open(str(path)) as doc:
        return [(c[0], *c[2], span["color"]) for span in doc[0].get_texttrace() for c in span["chars"]]


def test_characters_stay_where_they_were_with_far_fewer_operators(pdf):
    before, image = drawn(pdf), pymupdf.open(str(pdf))[0].get_pixmap(dpi=144).samples
    assert join_characters(pdf) == 1
    after = drawn(pdf)
    assert [(c[0], c[3]) for c in after] == [(c[0], c[3]) for c in before]
    assert all(abs(a[1] - b[1]) < 0.01 and abs(a[2] - b[2]) < 0.01 for a, b in zip(after, before))
    shown = pymupdf.open(str(pdf))[0].get_pixmap(dpi=144).samples
    assert sum(abs(a - b) > 80 for a, b in zip(shown, image)) == 0
    with pikepdf.open(str(pdf)) as doc:
        operators = [str(i.operator) for i in pikepdf.parse_content_stream(doc.pages[0])]
    # one for each line of the CID font; a standard font has no widths in the file, so its characters keep a position each
    assert operators.count("TJ") == 3 + len(SIMPLE) and operators.count("BT") == 3
    assert operators.count("S") == 1 and operators.count("f") == 1
    assert pdf.parent.joinpath(pdf.name + ".joined").exists() is False


def test_second_pass_changes_nothing(pdf):
    join_characters(pdf)
    before = pdf.read_bytes()
    assert join_characters(pdf) == 0
    assert pdf.read_bytes() == before


def test_font_without_known_widths_keeps_a_position_for_every_character():
    stream = (block("F1", 9, 10, 20, "<0001>") + block("F1", 9, 15.5, 20, "<0002>")).encode()
    joined = join_stream(stream, lambda _name: lambda _text: None)
    assert joined.split() == b"q 0 g 0 G BT /F1 9 Tf 1 0 0 1 10.000000 20 Tm [<0001>]TJ 1 0 0 1 15.500000 20 Tm [<0002>]TJ ET Q".split()


@pytest.mark.parametrize("state", ["/GS1 gs 0 g", "0 g 0 G /GS1 gs", "1 J 1 j 0 w", "1 J 0.5 w 0 0 1 rg"])
def test_state_repeated_from_the_source_page_is_kept_once(state):
    one = f"q{'' if state.startswith('/') else ' '}{state} BT/F1 10 Tf {{}} 20 TD <0001>Tj ET Q "
    other = "q/GS2 gs 0 g BT/F1 10 Tf 30 20 TD <0001>Tj ET Q "
    joined = join_stream((one.format(10) + one.format(15) + other + other).encode(), lambda _name: lambda _text: 500.0)
    assert joined.count(b"[<0001><0001>]TJ") == 1 and joined.count(b"BT") == 2
    assert joined.startswith(f"q {state} BT".encode()) and joined.count(b"/GS2 gs") == 1


@pytest.mark.parametrize(
    "stream",
    [
        b"q 0 g BT/F1 9 Tf 10 20 TD (ab)Tj ET Q q 0 g BT/F1 9 Tf 20 20 TD (cd)Tj ET Q ",  # not single characters
        b"q 0 g BT/F1 9 Tf 1 0 .2 1 10 20 Tm <01>Tj ET Q q 0 g BT/F1 9 Tf 1 0 .2 1 15 20 Tm <01>Tj ET Q ",  # slanted
        b"q 0 g BT/F1 9 Tf 10 20 TD <0001>Tj ET Q",  # alone
        b"q 1 0 0 1 0 0 cm /Im1 Do Q",
    ],
)
def test_anything_else_stays_byte_for_byte(stream):
    assert join_stream(stream, lambda _name: lambda _text: 500.0) == stream


def test_widths_of_a_simple_font():
    widths = _widths_of(pikepdf.Dictionary(Subtype=pikepdf.Name.TrueType, FirstChar=40, Widths=[333, 400, 500]))
    assert [widths(c) for c in (rb"(\()", b"<29>", rb"(\052)", b"(z)", b"<0029>")] == [333, 400, 500, None, None]
    stream = (block("F1", 10, 10, 20, "<28>") + block("F1", 10, 13.33, 20, "<29>") + block("F1", 10, 18, 20, "<2a>")).encode()
    assert b"[<28><29>-67<2a>]TJ" in join_stream(stream, lambda _name: widths)
