"""Put back together the words BabelDOC cuts in two at the end of a line.

Before each character BabelDOC asks whether the rest of its word still fits, but counts the width of that character twice. So a word that
just fits is accepted at a narrow letter and cut at the next wider one: "liê" at the end of a line, "n quan" on the next (about one line
break in twenty). The word does fit, so its second part is moved up behind the first, and the rest of the lower line takes its place.

Where a line was cut inside a word is told by the translation itself: a line break at a space is drawn without the space, so the page alone
does not tell the two apart. This works on the stream as BabelDOC writes it, one block a character, before `text_runs` joins them.
"""

import json
import re
from dataclasses import dataclass
from pathlib import Path

import pymupdf

from .babeldoc_tap import TRACKING_FILE
from .cjk import has_cjk
from .text_runs import CHARACTER

CONTEXT = (16, 8)  # characters on each side of a cut that must follow each other in the translation
SAME_LINE = 0.5  # baselines closer than this many font sizes are one line
WIDEST_GAP = 1.5  # a larger gap between two characters (in font sizes) starts something else: another column, a table cell
NEAR = 0.05  # how far the position read back may be from the one written (pt)
_MARKUP_RE = re.compile(r"</?style[^>]*>")
_FORMULA_RE = re.compile(r"\{v\d+\}")


@dataclass
class Glyph:
    """A character block of the stream: where its position is written, what it shows and how far it moves the pen."""

    block: re.Match[bytes]
    x: float
    y: float
    size: float
    char: str
    advance: float
    follows: bool  # nothing else is drawn between the character before and this one
    moved: bool = False


def translations(tap: Path) -> str:
    """Every translation of the run as plain text, one a line; a formula becomes a character no page shows."""
    tracking = json.loads((tap / TRACKING_FILE).read_text(encoding="utf-8"))
    paragraphs = [
        p["output"] for kind in ("page", "cross_page", "cross_column") for page in tracking.get(kind, []) for p in page["paragraph"]
    ]
    return "\n".join(" ".join(_FORMULA_RE.sub("\ufffc", _MARKUP_RE.sub("", str(text))).split()) for text in paragraphs)


def _to_pdf(page: pymupdf.Page) -> pymupdf.Matrix:
    """From what PyMuPDF reads back to the coordinates of the content stream."""
    return ~pymupdf.Matrix(page.transformation_matrix)


def _glyphs(data: bytes, page: pymupdf.Page) -> list[Glyph]:
    """The character blocks of `data` that the page shows where the block says, in drawing order."""
    to_pdf = _to_pdf(page)
    shown = [
        (pymupdf.Point(origin) * to_pdf, chr(code) if code > 0 else "\ufffd", box[2] - box[0])
        for span in page.get_texttrace()
        if tuple(span["dir"]) == (1.0, 0.0)
        for code, _, origin, box in span["chars"]
    ]
    found: list[Glyph] = []
    at = end = 0
    for block in CHARACTER.finditer(data):
        x, y = float(block["x"]), float(block["y"])
        # both lists are in drawing order; a character of something else drawn in between is skipped
        n = next((n for n in range(at, min(at + 400, len(shown))) if abs(shown[n][0].x - x) < NEAR and abs(shown[n][0].y - y) < NEAR), None)
        if n is None:
            continue
        found.append(Glyph(block, x, y, float(block["size"]), shown[n][1], shown[n][2], block.start() == end))
        at, end = n + 1, block.end()
    return found


def _next_to(before: Glyph, after: Glyph) -> bool:
    """Whether `after` continues the line of `before`."""
    gap = after.x - before.x - before.advance
    return abs(after.y - before.y) < SAME_LINE * before.size and -before.size < gap < WIDEST_GAP * before.size


def _line_end(glyphs: list[Glyph], start: int) -> int:
    end = start + 1
    while end < len(glyphs) and _next_to(glyphs[end - 1], glyphs[end]):
        end += 1
    return end


def _inside_a_word(before: str, after: str, text: str) -> bool:
    """Whether the line ending in `before` and the one starting with `after` were cut inside a word of `text`."""
    for n in CONTEXT:
        left, right = before[-n:], after[:n]
        if left + right in text:
            return f"{left} {right}" not in text
    return False


def _free(glyphs: list[Glyph], line: range, left: float, right: float) -> bool:
    """Whether nothing but the line itself is drawn between `left` and `right` at its height."""
    y, size = glyphs[line[-1]].y, glyphs[line[-1]].size
    return not any(
        abs(g.y - y) < 0.8 * size and g.x < right and g.x + g.advance > left + 0.1 for i, g in enumerate(glyphs) if i not in line
    )


def _rejoin(glyphs: list[Glyph], text: str, page_right: float) -> int:
    """Moves the second part of every word that was cut; returns how many there were."""
    done = line_start = 0
    for i in range(len(glyphs) - 1):
        last, first = glyphs[i], glyphs[i + 1]
        if _next_to(last, first):
            continue
        upper, line_start = range(line_start, i + 1), i + 1
        if has_cjk(last.char + first.char):  # Japanese has no words to keep whole: a line may end anywhere
            continue
        if not (last.char.isalnum() and first.char.isalnum() and first.follows and last.size == first.size):
            continue
        if not (first.x < last.x and 0 < last.y - first.y < 4 * last.size):
            continue
        end = _line_end(glyphs, i + 1)
        lower = glyphs[i + 1 : end]
        if not all(g.follows for g in lower):  # part of a formula may be drawn in between: it would stay behind
            continue
        if not _inside_a_word("".join(glyphs[n].char for n in upper), "".join(g.char for g in lower), text):
            continue
        cut = next((n for n, g in enumerate(lower) if not g.char.isalnum() and g.char not in ".,;:!?)]%”’"), len(lower))
        rest = next((n for n in range(cut, len(lower)) if not lower[n].char.isspace()), len(lower))
        up = last.x + last.advance - first.x
        right = lower[cut - 1].x + lower[cut - 1].advance + up
        if right > page_right or not _free(glyphs, upper, last.x + last.advance, right):
            continue
        back = first.x - lower[rest].x if rest < len(lower) else 0.0
        for n, g in enumerate(lower):
            g.moved = True
            if n < rest:
                g.x, g.y = g.x + up, last.y
            else:
                g.x += back
        line_start = i + 1 + rest
        done += 1
    return done


def rejoin_words(data: bytes, page: pymupdf.Page, text: str) -> bytes:
    """Content stream `data` of `page` with the words that were cut at a line end whole again; `text` holds the translations."""
    glyphs = _glyphs(data, page)
    if not _rejoin(glyphs, text, (page.rect * page.derotation_matrix * _to_pdf(page)).x1):
        return data
    out, done = [], 0
    for g in glyphs:
        if g.moved:
            x, y = g.block.span("x"), g.block.span("y")
            out += [data[done : x[0]], b"%.6g" % g.x if g.x < 1000 else b"%.3f" % g.x, data[x[1] : y[0]], b"%.7g" % g.y]
            done = y[1]
    return b"".join([*out, data[done:]])
