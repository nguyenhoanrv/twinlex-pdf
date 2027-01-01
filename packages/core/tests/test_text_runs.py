"""Test joining the text BabelDOC draws in pieces (packages/core/src/twinlex/text_runs.py).

uv run pytest -q packages/core/tests/test_text_runs.py
"""

from pathlib import Path

import pikepdf
import pymupdf
import pytest

from twinlex import resource_path
from twinlex.text_runs import _widths_of, join_characters, join_stream, restore_order

NOTO = str(resource_path("data", "fonts", "NotoSerif-Regular.ttf"))
TEXT = "Dịch từng dòng: AV To (1)\\"
OTHER = "Dòng thứ hai"
SIMPLE = "e.g. (AV) \\"


def block(font: str, size: float, x: float, y: float, operand: str) -> str:
    return f"BT /{font} {size} Tf 1 0 0 1 {x:.6f} {y} Tm {operand} Tj ET\n"


def characters(font: pymupdf.Font, name: str, text: str, x: float, y: float, size: float, color: str = "0 g 0 G") -> str:
    """`text` as BabelDOC writes it under a transparency: a text object for each character. `noto` is a CID font (glyph numbers), `helv` a
    simple one."""
    out = f"q {color}\n"
    for c in text:
        operand = f"<{font.has_glyph(ord(c)):04x}>" if name == "noto" else {"(": r"(\()", ")": r"(\))", "\\": r"(\\)"}.get(c, f"({c})")
        out += block(name, size, x, y, operand)
        x += font.glyph_advance(ord(c)) * size
    return out + "Q\n"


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
    assert operators.count("Tj") + operators.count("TJ") == 3 + len(SIMPLE) and operators.count("BT") == 4
    assert operators.count("S") == 1 and operators.count("f") == 1
    assert pdf.parent.joinpath(pdf.name + ".joined").exists() is False


def test_second_pass_changes_nothing(pdf):
    join_characters(pdf)
    before = pdf.read_bytes()
    assert join_characters(pdf) == 0
    assert pdf.read_bytes() == before


PARAGRAPHS = [  # lines with their place, and the color of the paragraph
    ([("Đoạn thứ nhất có", 20, 150), ("hai dòng.", 20, 138)], "0 g 0 G"),
    ([("Cột bên phải cũng", 200, 150), ("vậy, dài hơn nữa.", 200, 138)], "0 g 0 G"),
    ([("Chữ sáng trên nền tối", 20, 100), ("của trang quét.", 20, 88)], "0 Tr 1 g 1 G"),
]


def taking_turns(colors: bool) -> str:
    """`PARAGRAPHS` as BabelDOC writes them over a scanned page: the first character of each, then every second one, and so on."""
    font, size = pymupdf.Font(fontfile=NOTO), 9.0
    queues = []
    for lines, color in PARAGRAPHS:
        queues.append([])
        for text, x, y in lines:
            for c in text:
                place = f"1 0 0 1 {x:.6f} {y} Tm <{font.has_glyph(ord(c)):04X}> Tj\n"
                queues[-1].append((color if colors else "0 g 0 G", place))
                x += font.glyph_advance(ord(c)) * size
    mixed = [queue[n] for n in range(max(map(len, queues))) for queue in queues if n < len(queue)]
    out, current = "", ""
    for color, place in mixed:
        if color != current:
            out += ("ET\nQ\n" if current else "") + f"q {color}\nBT /noto {size} Tf "
            current = color
        out += place
    return out + "ET\nQ\n"


@pytest.mark.parametrize("colors", [False, True])
@pytest.mark.parametrize("in_form", [False, True])
def test_paragraphs_that_take_turns_are_read_one_after_another(tmp_path, colors, in_form):
    doc = pymupdf.open()
    page = doc.new_page(width=400, height=200)
    page.insert_font(fontname="noto", fontfile=NOTO)
    page.insert_text((0, 0), " ")
    doc.update_stream(page.get_contents()[0], ("0.5 g 0 80 200 40 re f\n" + ("" if in_form else taking_turns(colors))).encode())
    path = tmp_path / "scan.pdf"
    doc.save(str(path))
    if in_form:  # the text layer of a scanned page is a form
        with pikepdf.open(str(path), allow_overwriting_input=True) as made:
            form = made.make_stream(taking_turns(colors).encode(), Type=pikepdf.Name.XObject, Subtype=pikepdf.Name.Form)
            form.BBox, form.Resources = pikepdf.Array([0, 0, 400, 200]), made.pages[0].Resources
            made.pages[0].Resources = pikepdf.Dictionary(XObject=pikepdf.Dictionary(OCR=form))
            made.pages[0].contents_add(b"/OCR Do")
            made.save(str(path))
    before, image = drawn(path), pymupdf.open(str(path))[0].get_pixmap(dpi=100).samples
    assert restore_order(path) == 1
    after = drawn(path)
    wanted = [text for lines, _ in PARAGRAPHS for text, _, _ in lines]
    assert "".join(chr(c[0]) for c in after).replace("\xa0", " ") == "".join(wanted)
    for a, b in zip(*[sorted(text, key=lambda c: (c[0], round(c[2]), c[1])) for text in (after, before)], strict=True):
        assert (a[0], a[3]) == (b[0], b[3]) and abs(a[1] - b[1]) < 0.01 and abs(a[2] - b[2]) < 0.01
    assert sum(abs(a - b) > 80 for a, b in zip(pymupdf.open(str(path))[0].get_pixmap(dpi=100).samples, image)) == 0
    assert restore_order(path) == 0


def test_text_in_order_and_scattered_characters_keep_their_order(pdf):
    """A table of single characters has no paragraphs to put in order."""
    before = pdf.read_bytes()
    assert restore_order(pdf) == 0 and pdf.read_bytes() == before
    cells = "q 0 g\n" + "".join(block("noto", 9, 40 * (i % 7), 190 - 20 * (i // 7), "<0026>") for i in range(49)) + "Q\n"
    with pikepdf.open(str(pdf), allow_overwriting_input=True) as doc:
        doc.pages[0].Contents = doc.make_stream(cells.encode())
        doc.save(str(pdf))
    assert restore_order(pdf) == 0


def unknown(_name):
    return 0, lambda _code: None


def half(_name):
    return 2, lambda _code: 500.0


def test_font_without_known_widths_keeps_a_position_for_every_character():
    stream = ("q 0 g\n" + block("F1", 9, 10, 20, "<0001>") + block("F1", 9, 15.5, 20, "<0002>") + "Q").encode()
    joined = join_stream(stream, unknown)
    assert joined.split() == b"q 0 g BT /F1 9 Tf 1 0 0 1 10 20 Tm <0001>Tj 1 0 0 1 15.5 20 Tm <0002>Tj ET Q".split()


def test_strings_that_follow_each_other_become_one():
    """BabelDOC ends a string at a small gap and at a new position."""
    stream = b"BT /F1 10 Tf 1 0 0 1 10 20 Tm <00010002> Tj\n1 0 0 1 20 20 Tm <0003> Tj\n"
    stream += b"1 0 0 1 24.5 20 Tm <0004> Tj\n1 0 0 1 10 8 Tm <0005> Tj ET"
    assert join_stream(stream, half) == b"BT /F1 10 Tf 1 0 0 1 10 20 Tm [<000100020003>50<0004>]TJ 1 0 0 1 10 8 Tm <0005>Tj ET"


def test_text_cleaned_by_mupdf_is_read_too():
    """Positions relative to the one before, and the color repeated before every character."""
    more = b"0 G 5 0 TD <0002>Tj " * 4
    stream = b"q BT/F1 10 Tf 10 20 TD <0001>Tj " + more + b"0 G -20 -12 TD <0004>Tj ET Q"
    joined = join_stream(stream, half)
    assert joined == b"q BT /F1 10 Tf 1 0 0 1 10 20 Tm <0001>Tj 0 G 1 0 0 1 15 20 Tm <0002000200020002>Tj 1 0 0 1 10 8 Tm <0004>Tj ET Q"


def test_a_state_is_set_again_after_another_one():
    """`gs` may change any of them, and a color takes the place of the one before, whatever its operator."""
    one = "1 0 0 1 {} 20 Tm <0001> Tj "
    stream = "BT /F1 10 Tf 0 g " + one.format(10) + "1 0 0 rg " + one.format(15) + "0 g " + one.format(20) + "/GS2 gs 0 g " + one.format(25)
    joined = join_stream((stream + " " * 200 + "ET").encode(), half)
    assert joined.count(b"0 g") == 3 and joined.count(b"rg") == 1 and joined.count(b"/GS2 gs") == 1


@pytest.mark.parametrize(
    "stream",
    [
        b"BT /F1 9 Tf 1 0 .2 1 10 20 Tm <0001> Tj ET\nBT /F1 9 Tf 1 0 .2 1 15 20 Tm <0001> Tj ET\n",  # slanted
        b"BT /F1 9 Tf 0 1 -1 0 10 20 Tm <0001> Tj ET\nBT /F1 9 Tf 0 1 -1 0 10 25 Tm <0001> Tj ET\n",  # turned
        b"2 Tc BT /F1 9 Tf 1 0 0 1 10 20 Tm <00010001> Tj 1 0 0 1 30 20 Tm <0001> Tj ET\n",  # spaced: the widths do not tell where
        b"BT <0001> Tj ET BT <0001> Tj ET",  # font set elsewhere
        b"BT/F1 9 Tf 10 20 TD <0001>Tj ET",  # alone
        b"q 1 0 0 1 0 0 cm /Im1 Do Q",
    ],
)
def test_anything_else_stays_byte_for_byte(stream):
    assert join_stream(stream, half) == stream


def test_widths_of_a_simple_font():
    length, widths = _widths_of(pikepdf.Dictionary(Subtype=pikepdf.Name.TrueType, FirstChar=40, Widths=[333, 400, 500]))
    assert length == 1 and [widths(c) for c in (b"(", b")", b"*", b"z")] == [333, 400, 500, None]
    stream = (block("F1", 10, 10, 20, r"(\()") + block("F1", 10, 13.33, 20, r"(\051)") + block("F1", 10, 18, 20, "<2a>")).encode()
    assert b"[<2829>-67<2a>]TJ" in join_stream(stream, lambda _name: (length, widths))
