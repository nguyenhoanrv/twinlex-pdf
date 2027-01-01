"""Join the characters BabelDOC draws one by one into lines of text.

BabelDOC writes every character, spaces included, as a block of its own (`q 0 g 0 G BT/Font 9.27 Tf 72.03 769.76 TD <003e>Tj ET Q`): nine
operators a character, 30 000 to 40 000 a page where the source page has a few hundred. The app draws a page on the thread that also scrolls
it, so a translated page scrolled in jerks. `join_characters` rewrites a run of such blocks with the same font, size, color and
transparency as one block, with one `TJ` for the characters that share a baseline. Every character stays where it was, in the same order.

Only blocks of exactly that form are touched; anything else in the page stays byte for byte.
"""

import os
import re
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

import pikepdf

_NUMBER = rb"-?\d*\.?\d+"
_NAME = rb"/[^\s/<>()\[\]{}%]+"
# what BabelDOC repeats from the source page before a character: color, transparency (an ExtGState), line style and flatness
_STATE = rb"(?:(?:" + _NUMBER + rb"\s+){1,4}(?:g|G|rg|RG|k|K)|" + _NUMBER + rb"\s+[Jjwi]|" + _NAME + rb"\s+gs)\s+"
CHARACTER = re.compile(
    rb"q(?:\s+|(?=/))(?P<state>(?:" + _STATE + rb")*)BT\s*/(?P<font>[^\s/<>()\[\]{}%]+)\s+(?P<size>" + _NUMBER + rb")\s+Tf\s+"
    rb"(?P<x>" + _NUMBER + rb")\s+(?P<y>" + _NUMBER + rb")\s+TD\s*"
    rb"(?P<text><[0-9A-Fa-f]+>|\((?:[^()\\]|\\[^0-9\r\n]|\\[0-7]{3})\))\s*Tj\s+ET\s+Q(?=\s|$)\s*"
)
_ESCAPES = {b"n": 10, b"r": 13, b"t": 9, b"b": 8, b"f": 12}

Widths = Callable[[bytes], float | None]  # string operand of one character -> its advance in 1/1000 of the font size


@dataclass
class _Character:
    x: float
    y: bytes
    place: bytes
    text: bytes


def _code(text: bytes) -> int:
    """Character code of a one-character string operand."""
    if text.startswith(b"<"):
        return int(text[1:-1], 16)
    inner = text[1:-1]
    if not inner.startswith(b"\\"):
        return inner[0]
    return int(inner[1:], 8) if len(inner) == 4 else _ESCAPES.get(inner[1:], inner[1])


def _cid_widths(font: pikepdf.Object) -> dict[int, float]:
    """The `/W` array of a CID font: `first [w w ...]` and `first last w`."""
    widths: dict[int, float] = {}
    items = list(font.get("/W", []))  # pyright: ignore[reportArgumentType] - a pikepdf array is iterable
    i = 0
    while i + 1 < len(items):
        first, second = int(items[i]), items[i + 1]
        if isinstance(second, pikepdf.Array):
            widths.update((first + n, float(w)) for n, w in enumerate(second))  # pyright: ignore[reportArgumentType]
            i += 2
        else:
            widths.update(dict.fromkeys(range(first, int(second) + 1), float(items[i + 2])))
            i += 3
    return widths


def _widths_of(font: pikepdf.Object) -> Widths:
    """How far each character of `font` moves the pen; None where that is not certain (then the character gets its own position)."""
    kind = str(font.get("/Subtype", ""))
    if kind == "/Type0" and str(font.get("/Encoding", "")) == "/Identity-H":
        descendant = font["/DescendantFonts"][0]
        cid, default = _cid_widths(descendant), float(descendant.get("/DW", 1000))
        return lambda text: cid.get(_code(text), default) if len(text) == 6 and text.startswith(b"<") else None
    if kind in ("/Type1", "/TrueType", "/MMType1") and "/Widths" in font and "/FirstChar" in font:
        first, simple = int(font["/FirstChar"]), [float(w) for w in font["/Widths"]]  # pyright: ignore[reportArgumentType, reportGeneralTypeIssues]

        def width(text: bytes) -> float | None:
            if text.startswith(b"<") and len(text) != 4:
                return None
            at = _code(text) - first
            return simple[at] if 0 <= at < len(simple) else None

        return width
    return lambda _: None


def _line(line: list[_Character], size: float, widths: Widths) -> bytes:
    """`TJ` operand for characters on one baseline: the gap between where the pen is and where the next character starts goes in between."""
    parts, pen = [line[0].text], 0.0
    for before, char in zip(line, line[1:]):
        advance = widths(before.text)
        assert advance is not None  # `_joined` ends the line at a character without a known width
        pen += advance
        shift = round(pen - (char.x - line[0].x) * 1000 / size, 2)
        if shift:
            parts.append(b"%g" % shift if abs(shift) < 1e4 else b"%.2f" % shift)
            pen -= shift
        parts.append(char.text)
    return b"[" + b"".join(parts) + b"]TJ"


def _joined(run: list[re.Match[bytes]], widths: Widths) -> bytes:
    """One text block for `run`: consecutive character blocks with the same graphics state, font and size."""
    size = float(run[0]["size"])
    lines: list[list[_Character]] = []
    for m in run:
        char = _Character(float(m["x"]), m["y"], m["x"] + b" " + m["y"], m["text"])
        if size > 0 and lines and lines[-1][-1].y == char.y and widths(lines[-1][-1].text) is not None:
            lines[-1].append(char)
        else:
            lines.append([char])
    body = b" ".join(b"1 0 0 1 " + line[0].place + b" Tm " + _line(line, size, widths) for line in lines)
    return b"q " + run[0]["state"] + b"BT /" + run[0]["font"] + b" " + run[0]["size"] + b" Tf " + body + b" ET Q\n"


def join_stream(data: bytes, widths_of: Callable[[bytes], Widths]) -> bytes:
    """Content stream `data` with its runs of character blocks joined. `widths_of`: font resource name -> widths of that font."""
    out: list[bytes] = []
    run: list[re.Match[bytes]] = []
    done = 0

    def flush() -> None:
        if len(run) > 1:
            out.append(_joined(run, widths_of(run[0]["font"])))
        elif run:
            out.append(run[0][0])
        run.clear()

    for m in CHARACTER.finditer(data):
        if m.start() > 0 and data[m.start() - 1 : m.start()] not in (b" ", b"\n", b"\r", b"\t"):
            continue  # the q ends another word
        if run and (m.start() != done or any(m[k] != run[0][k] for k in ("state", "font", "size"))):
            flush()
        if m.start() != done:
            out.append(data[done : m.start()])
        run.append(m)
        done = m.end()
    flush()
    out.append(data[done:])
    return b"".join(out)


def _page_widths(page: pikepdf.Page, known: dict[tuple[int, int], Widths]) -> Callable[[bytes], Widths]:
    fonts = page.resources.get("/Font", {})

    def widths_of(name: bytes) -> Widths:
        font = fonts.get("/" + name.decode("latin-1"))
        if font is None or b"#" in name:
            return lambda _: None
        if not font.is_indirect:
            return _widths_of(font)
        if font.objgen not in known:
            known[font.objgen] = _widths_of(font)
        return known[font.objgen]

    return widths_of


def join_characters(pdf: Path, repair: Callable[[int, bytes], bytes] = lambda index, data: data) -> int:
    """Joins the characters of every page of `pdf`, in place, and returns how many pages changed. On an error the file is untouched.
    `repair` gets the content of each page (by its index) first and returns what to join."""
    changed = 0
    tmp = pdf.with_name(pdf.name + ".joined")
    try:
        with pikepdf.open(str(pdf)) as doc:
            known: dict[tuple[int, int], Widths] = {}
            for index, page in enumerate(doc.pages):
                if "/Contents" not in page.obj:
                    continue
                contents = page.obj["/Contents"]
                streams = list(contents) if isinstance(contents, pikepdf.Array) else [contents]  # pyright: ignore[reportArgumentType]
                data = b"\n".join(s.read_bytes() for s in streams)
                joined = join_stream(repair(index, data), _page_widths(page, known))
                if joined != data:
                    page.obj["/Contents"] = doc.make_stream(joined)
                    changed += 1
            if changed:
                doc.save(str(tmp), compress_streams=True)
        if changed:
            os.replace(tmp, pdf)
    finally:
        tmp.unlink(missing_ok=True)
    return changed
