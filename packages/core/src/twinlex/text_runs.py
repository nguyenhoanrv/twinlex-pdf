"""Join the text BabelDOC draws in pieces into lines, and let `word_breaks` move characters on the way.

BabelDOC writes characters that directly follow each other as one string, but starts again at every small gap, and under a transparency
(an ExtGState) each character, spaces included, is a text object of its own: `BT /Font 9.27 Tf 1 0 0 1 72.03 769.76 Tm <003E> Tj ET`. That
is thousands of operators a page where the source page has a few hundred, and the app draws pages while the reader scrolls.
`join_characters` rewrites such text objects as one, with one `TJ` for the characters of a font that share a baseline. Every character stays
where it was, in the same order.

Only text objects that hold nothing but level text at stated positions are touched; anything else in the page stays byte for byte.
`restore_order` comes first: over the picture of a scanned page BabelDOC draws the first character of every paragraph, then every second
one, and so on. The page looks right, but text selected, searched or copied from it is a jumble.

MuPDF, which cleans the pages of some documents, writes the same objects a little differently (`TD`, colors inside): both are read.
"""

import functools
import os
import re
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from pathlib import Path

import pikepdf

_NUMBER = rb"-?\d*\.?\d+"
_NAME = rb"/[^\s/<>()\[\]{}%]+"
_STRING = rb"(?:<[0-9A-Fa-f\s]*>|\((?:[^()\\]|\\.)*\))"
# what may be repeated from the source page before a character: color, transparency (an ExtGState), line style and flatness
_STATE = rb"(?:(?:" + _NUMBER + rb"\s+){1,4}(?:g|G|rg|RG|k|K)|" + _NUMBER + rb"\s+[Jjwi]|" + _NAME + rb"\s+gs)(?=[\s/]|$)"
_ITEM = re.compile(
    rb"\s*(?:"
    rb"(?P<string>" + _STRING + rb")\s*Tj"
    rb"|\[(?P<array>(?:\s*(?:" + _STRING + rb"|" + _NUMBER + rb"))*+)\s*\]\s*TJ"
    rb"|(?:1\s+0\s+0\s+1\s+(?P<x>" + _NUMBER + rb")\s+(?P<y>" + _NUMBER + rb")\s+Tm)"
    rb"|(?:(?P<dx>" + _NUMBER + rb")\s+(?P<dy>" + _NUMBER + rb")\s+T[dD])"
    rb"|(?:/(?P<font>[^\s/<>()\[\]{}%]+)\s+(?P<size>" + _NUMBER + rb")\s+Tf)"
    rb"|(?P<state>" + _STATE + rb")"
    rb"|(?P<end>ET)"
    rb")(?=[\s/<(]|$)",
    re.DOTALL,
)
_PART = re.compile(rb"(?P<string>" + _STRING + rb")|(?P<shift>" + _NUMBER + rb")", re.DOTALL)
_BEGIN = re.compile(rb"(?<!\S)BT(?=[\s/])")
NEAR = 0.05  # how far two places may be apart to count as the same (pt)
# between two text objects: nothing that draws or moves what follows
_NOTHING_DRAWN = re.compile(rb"(?:\s+|[qQ](?=\s|/|$)|" + _STATE + rb")*+")
# a text object in a group of its own with its state; the `Q` ends the group before
_OWN_STATE = re.compile(rb"(?:\s*Q\s+|(?<!\S))q\s+(?P<state>(?:" + _STATE + rb"\s*|\d\s+Tr\s+)*+)\Z")
# Spacing, scaling or rise set for the text: the characters are not where the widths of the font say
_ADJUSTED = re.compile(rb"(?<!\S)(?!(?:0|100)(?:\.0*)?\s+T)" + _NUMBER + rb"\s+T[cwzs](?=\s|$)")
_FILL, _STROKE = (b"g", b"rg", b"k"), (b"G", b"RG", b"K")

Widths = Callable[[bytes], float | None]  # code of one character -> its advance in 1/1000 of the font size


@dataclass
class Glyph:
    """A character of a text object: where it is drawn and how far it moves the pen."""

    x: float
    y: float
    size: float
    font: bytes
    code: bytes  # several characters when the widths of the font are not known
    advance: float | None
    follows: bool  # nothing else is drawn between the character before and this one
    char: str = ""  # what the page shows here, and how wide (filled in by word_breaks)
    width: float = 0.0
    moved: bool = False


Repair = Callable[[list[Glyph]], None]


@dataclass
class _TextObject:
    start: int
    end: int
    items: list[Glyph | bytes] = field(default_factory=list)  # in drawing order; bytes: an operator that sets the graphics state

    @property
    def glyphs(self) -> Iterator[Glyph]:
        return (item for item in self.items if isinstance(item, Glyph))


@functools.lru_cache(maxsize=4096)
def _bytes_of(string: bytes) -> bytes:
    return bytes(pikepdf.Object.parse(string))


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


def _widths_of(font: pikepdf.Object) -> tuple[int, Widths]:
    """How many bytes a character of `font` takes (0: not known), and how far it moves the pen; None where that is not certain (then the
    character after it gets its own position)."""
    kind = str(font.get("/Subtype", ""))
    if kind == "/Type0" and str(font.get("/Encoding", "")) == "/Identity-H":
        descendant = font["/DescendantFonts"][0]
        cid, default = _cid_widths(descendant), float(descendant.get("/DW", 1000))
        return 2, lambda code: cid.get(int.from_bytes(code), default)
    if kind in ("/Type1", "/TrueType", "/MMType1") and "/Widths" in font and "/FirstChar" in font:
        first, simple = int(font["/FirstChar"]), [float(w) for w in font["/Widths"]]  # pyright: ignore[reportArgumentType, reportGeneralTypeIssues]

        def width(code: bytes) -> float | None:
            at = code[0] - first
            return simple[at] if 0 <= at < len(simple) else None

        return 1, width
    return 0, lambda _: None


def _shown(string: bytes, font: tuple[int, Widths], size: float) -> Iterator[tuple[bytes, float | None]]:
    """The characters of a string with their advances, or the whole string when one of them is not known."""
    length, width = font
    if length and len(string) % length == 0:
        codes = [string[i : i + length] for i in range(0, len(string), length)]
        advances = [width(code) for code in codes]
        if None not in advances[:-1]:  # nothing is placed by the advance of the last one
            yield from ((code, None if w is None else w * size / 1000) for code, w in zip(codes, advances))
            return
    yield string, None


def _read(data: bytes, start: int, widths_of: Callable[[bytes], tuple[int, Widths]], follows: bool) -> _TextObject | None:
    """The text object that begins at `start`; None when it holds anything but level text at stated positions."""
    found = _TextObject(start, start)
    at, font, size = start + 2, b"", 0.0
    x = y = 0.0
    placed = False  # the pen is where the last position operator put it
    while item := _ITEM.match(data, at):
        at = item.end()
        kind = item.lastgroup
        if kind == "end":
            found.end = at
            return found
        if kind == "state":
            found.items.append(item["state"])
        elif kind == "size":
            font, size = item["font"], float(item["size"])
        elif kind == "y":
            x, y, placed = float(item["x"]), float(item["y"]), True
        elif kind == "dy":
            x, y, placed = x + float(item["dx"]), y + float(item["dy"]), True
        else:
            if not (font and size > 0 and placed):
                return None
            pen: float | None = x
            for part in _PART.finditer(item["string"] or item["array"]):
                if pen is None:  # after a character of unknown width
                    return None
                if part["shift"]:
                    pen -= float(part["shift"]) * size / 1000
                    continue
                for code, advance in _shown(_bytes_of(part["string"]), widths_of(font), size):
                    assert pen is not None  # only the last character of a string can have no width
                    found.items.append(Glyph(pen, y, size, font, code, advance, follows))
                    pen, follows = None if advance is None else pen + advance, True
            placed = False
    return None


def _objects(data: bytes, widths_of: Callable[[bytes], tuple[int, Widths]]) -> list[_TextObject]:
    found: list[_TextObject] = []
    for begin in _BEGIN.finditer(data):
        follows = bool(found) and _NOTHING_DRAWN.fullmatch(data, found[-1].end, begin.start()) is not None
        text = _read(data, begin.start(), widths_of, follows)
        if text is not None and any(text.glyphs):
            found.append(text)
    return found


def _number(value: float) -> bytes:
    return (b"%.6f" % value).rstrip(b"0").rstrip(b".")


def _line(line: list[Glyph]) -> bytes:
    """Characters on one baseline: the gap between where the pen is and where the next character starts goes in between."""
    parts, pen = [line[0].code.hex().encode()], line[0].x
    for before, glyph in zip(line, line[1:]):
        assert before.advance is not None  # `_drawn` ends the line at a character without a known width
        pen += before.advance
        shift = round((pen - glyph.x) * 1000 / glyph.size, 2)
        if shift:
            parts.append(_number(shift))
            pen -= shift * glyph.size / 1000
            parts.append(b"")
        parts[-1] += glyph.code.hex().encode()
    place = b"1 0 0 1 " + _number(line[0].x) + b" " + _number(line[0].y) + b" Tm "
    strings = b"".join(part if i % 2 else b"<" + part + b">" for i, part in enumerate(parts))
    return place + (strings + b"Tj" if len(parts) == 1 else b"[" + strings + b"]TJ")


def _drawn(items: list[Glyph | bytes]) -> bytes:
    """One text object for `items`, without the operators that set a state that is already set."""
    out: list[bytes] = [b"BT"]
    line: list[Glyph] = []
    font: tuple[bytes, float] | None = None
    state: dict[bytes, bytes] = {}

    def flush() -> None:
        if line:
            out.append(_line(line))
            line.clear()

    for item in items:
        if isinstance(item, bytes):
            operator = item.split()[-1]
            kind = b"fill" if operator in _FILL else b"stroke" if operator in _STROKE else operator
            if state.get(kind) == item and operator != b"gs":
                continue
            if operator == b"gs":  # may set any of the others
                state.clear()
            state[kind] = item
            flush()
            out.append(item)
            continue
        if font != (item.font, item.size):
            flush()
            font = item.font, item.size
            out.append(b"/" + item.font + b" " + _number(item.size) + b" Tf")
        elif line and (line[-1].advance is None or abs(line[-1].y - item.y) > 1e-6):
            flush()
        line.append(item)
    flush()
    return b" ".join([*out, b"ET"])


def join_stream(data: bytes, widths_of: Callable[[bytes], tuple[int, Widths]], repair: Repair | None = None) -> bytes:
    """Content stream `data` with its text objects joined. `widths_of`: font resource name -> widths of that font. `repair` may move the
    characters first."""
    if _ADJUSTED.search(data):
        return data
    objects = _objects(data, widths_of)
    if repair is not None:
        repair([glyph for text in objects for glyph in text.glyphs])
    out: list[bytes] = []
    done = i = 0
    while i < len(objects):
        last = i
        while last + 1 < len(objects) and not data[objects[last].end : objects[last + 1].start].strip():
            last += 1
        group = objects[i : last + 1]
        start, end = group[0].start, group[-1].end
        joined = _drawn([item for text in group for item in text.items])
        if len(joined) < end - start or any(glyph.moved for text in group for glyph in text.glyphs):
            out += [data[done:start], joined]
            done = end
        i = last + 1
    return b"".join([*out, data[done:]])


def _next(before: Glyph, after: Glyph) -> bool:
    """Whether `after` is drawn right behind `before`."""
    return abs(after.y - before.y) < NEAR and before.advance is not None and abs(after.x - before.x - before.advance) < 0.05 * before.size


def _fit(line: list[Glyph], left: float, glyph: Glyph) -> int | None:
    """How well `glyph` continues the paragraph that `line` ends and whose first character is at `left`: 0 is best."""
    last = line[-1]
    if _next(last, glyph):
        return 0
    size = last.size
    if 0 < last.y - glyph.y < 3 * size and glyph.x <= last.x and abs(glyph.x - left) < 3 * size:
        return 1  # the next line, also after an indented first one
    if abs(glyph.y - last.y) < NEAR and 0 < glyph.x - last.x < 2.5 * size:
        return 2  # a small gap, such as a formula
    return None


def _paragraphs(glyphs: list[Glyph]) -> list[list[Glyph]]:
    """`glyphs`, where the paragraphs take turns character by character, sorted by paragraph."""
    found: list[list[Glyph]] = []
    turn = 0  # the paragraph after the one that had the last character is the first to ask
    for glyph in glyphs:
        fits = [
            (fit, n, i) for n in range(len(found)) if (fit := _fit(found[i := (turn + n) % len(found)], found[i][0].x, glyph)) is not None
        ]
        if fits:
            i = min(fits)[2]
            found[i].append(glyph)
        else:
            i = len(found)
            found.append([glyph])
        turn = i + 1
    return found


def _ordered(glyphs: list[Glyph]) -> float:
    """The share of characters that are drawn right behind the one before."""
    return sum(map(_next, glyphs, glyphs[1:])) / len(glyphs)


def sort_stream(data: bytes, widths_of: Callable[[bytes], tuple[int, Widths]]) -> bytes:
    """Content stream `data` with the text whose paragraphs take turns character by character in reading order."""
    out: list[bytes] = []
    done = 0
    for region in _regions(data, _objects(data, widths_of)):
        glyphs = [glyph for _, text in region for glyph in text.glyphs]
        if _ordered(glyphs) > 0.5 or any(isinstance(item, bytes) for _, text in region for item in text.items):
            continue
        by_state: dict[bytes, list[Glyph]] = {}
        for state, text in region:
            by_state.setdefault(state, []).extend(text.glyphs)
        in_order = {state: [glyph for paragraph in _paragraphs(mixed) for glyph in paragraph] for state, mixed in by_state.items()}
        if sum(_ordered(part) * len(part) for part in in_order.values()) < 0.7 * len(glyphs):  # single characters that belong nowhere
            continue
        start, end = region[0][1].start, region[-1][1].end
        objects = [(state, _drawn([*part])) for state, part in in_order.items()]  # the first one follows its state, already in `data`
        out += [data[done:start], objects[0][1], *(b"\nQ\nq " + state + b"\n" + text for state, text in objects[1:])]
        done = end
    return b"".join([*out, data[done:]])


def _regions(data: bytes, objects: list[_TextObject]) -> Iterator[list[tuple[bytes, _TextObject]]]:
    """Text objects with nothing but a change of state between them, each with its state."""
    region: list[tuple[bytes, _TextObject]] = []
    for text in objects:
        before = _OWN_STATE.search(data, region[-1][1].end if region else max(0, text.start - 300), text.start)
        if region and (before is None or before.start() != region[-1][1].end):
            yield region
            region = []
            before = _OWN_STATE.search(data, max(0, text.start - 300), text.start)
        region.append((before["state"].strip() if before else b"", text))
    if region:
        yield region


def _page_widths(resources: pikepdf.Object, known: dict[tuple[int, int], tuple[int, Widths]]) -> Callable[[bytes], tuple[int, Widths]]:
    fonts = resources.get("/Font", {})

    @functools.lru_cache(maxsize=None)
    def widths_of(name: bytes) -> tuple[int, Widths]:
        font = fonts.get("/" + name.decode("latin-1"))
        if font is None or b"#" in name:
            return 0, lambda _: None
        if not font.is_indirect:
            return _widths_of(font)
        if font.objgen not in known:
            known[font.objgen] = _widths_of(font)
        return known[font.objgen]

    return widths_of


def _rewrite(pdf: Path, change: Callable[[pikepdf.Pdf, int, pikepdf.Page], bool]) -> int:
    """Passes every page of `pdf` through `change`, in place, and returns how many pages it changed. On an error the file is untouched."""
    changed = 0
    tmp = pdf.with_name(pdf.name + ".joined")
    try:
        with pikepdf.open(str(pdf)) as doc:
            for index, page in enumerate(doc.pages):
                changed += change(doc, index, page)
            if changed:
                doc.save(str(tmp), compress_streams=True)
        if changed:
            os.replace(tmp, pdf)
    finally:
        tmp.unlink(missing_ok=True)
    return changed


def _content(page: pikepdf.Page) -> bytes:
    contents = page.obj.get("/Contents", pikepdf.Array())
    streams = list(contents) if isinstance(contents, pikepdf.Array) else [contents]  # pyright: ignore[reportArgumentType]
    return b"\n".join(s.read_bytes() for s in streams)


def restore_order(pdf: Path) -> int:
    """Puts the text of every page of `pdf`, and of the forms on it, back in reading order (see `sort_stream`), in place, and returns how
    many pages changed. On an error the file is untouched."""
    known: dict[tuple[int, int], tuple[int, Widths]] = {}
    seen: set[tuple[int, int]] = set()

    def change(doc: pikepdf.Pdf, _index: int, page: pikepdf.Page) -> bool:
        data = _content(page)
        in_order = sort_stream(data, _page_widths(page.resources, known))
        if changed := in_order != data:
            page.obj["/Contents"] = doc.make_stream(in_order)
        for form in page.resources.get("/XObject", {}).values():
            if form.get("/Subtype") != "/Form" or form.objgen in seen:
                continue
            seen.add(form.objgen)
            data = form.read_bytes()
            in_order = sort_stream(data, _page_widths(form.get("/Resources", page.resources), known))
            if in_order != data:
                form.write(in_order)
                changed = True
        return changed

    return _rewrite(pdf, change)


def join_characters(pdf: Path, repair: Callable[[int, list[Glyph]], None] | None = None) -> int:
    """Joins the characters of every page of `pdf`, in place, and returns how many pages changed. On an error the file is untouched.
    `repair` gets the characters of each page (by its index) first and may move them."""
    known: dict[tuple[int, int], tuple[int, Widths]] = {}

    def change(doc: pikepdf.Pdf, index: int, page: pikepdf.Page) -> bool:
        data = _content(page)
        joined = join_stream(data, _page_widths(page.resources, known), functools.partial(repair, index) if repair else None)
        if joined == data:
            return False
        page.obj["/Contents"] = doc.make_stream(joined)
        return True

    return _rewrite(pdf, change)
