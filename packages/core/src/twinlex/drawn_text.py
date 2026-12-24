"""Find where BabelDOC drew each translated paragraph, by reading the characters of its output PDF back.

BabelDOC draws a paragraph as one run of characters, starting at the top left corner of the source paragraph. So the characters of a
page, in drawing order and without spaces, contain every translated paragraph as one substring, and when the same text is drawn more
than once (table cells, running headers) the right occurrence is the one that starts nearest that corner. Reading the PDF keeps only one
page in memory; the alternative, BabelDOC's own typesetting data, only comes as one JSON of the whole document that needs about 58 MB of
memory per page to write.
"""

import re
from dataclasses import dataclass

import pymupdf

FORMULA_SLACK = 8  # characters a formula may have in the PDF beyond those BabelDOC reported (accents, roots drawn as several glyphs)
NEAR = 40.0  # a paragraph starts within this many points of the corner of its source box, plus the height of the box
DESCENT = 0.25  # how far letters reach below the baseline (g, p, the dot below in Vietnamese), as a part of the font size
MIN_PIECE = 6  # shortest run of characters trusted on its own when the whole paragraph is not found


@dataclass
class Wanted:
    """A paragraph to look for: its source box on the page, and its translation cut at the formulas. `formulas[i]` is the number of
    characters of the formula between `texts[i]` and `texts[i + 1]`."""

    source: pymupdf.Rect
    texts: list[str]
    formulas: list[int]


def _squeeze(text: str) -> str:
    return "".join(c for c in text if not c.isspace())


class PageText:
    """The characters of a page in drawing order, without spaces: `text[i]` is drawn at `boxes[i]`."""

    def __init__(self, page: pymupdf.Page):
        chars: list[str] = []
        self.boxes: list[tuple[float, float, float, float]] = []
        for span in page.get_texttrace():
            size = span["size"]
            for code, _, origin, bbox in span["chars"]:
                char = chr(code) if code > 0 else "\ufffd"
                if not char.isspace():
                    chars.append(char)
                    # from the baseline up by the font size, as BabelDOC measures characters: glyph heights of PyMuPDF depend on the font
                    self.boxes.append((bbox[0], origin[1] - size, bbox[2], origin[1]))
        self.text = "".join(chars)
        self.used: list[tuple[int, int]] = []

    def _distance(self, start: int, source: pymupdf.Rect) -> float:
        x0, y0, _, _ = self.boxes[start]
        return abs(x0 - source.x0) + abs(y0 - source.y0)

    def _spans(self, texts: list[str], gaps: list[range], starts: list[int]) -> dict[int, int]:
        """Where `texts` follow each other with `gaps[i]` characters between text i and i + 1: start -> end, for each of `starts`. When
        several gaps fit, the one that comes first in its range is taken.

        Not a regular expression: with many formulas between short texts, one tries every combination of gaps and may never finish. Here
        each text is tried once at each position."""
        at = [{p for p in starts if self.text.startswith(texts[0], p)}]  # positions where text i can start
        for before, text, gap in zip(texts[:-1], texts[1:], gaps, strict=True):
            found = {p + len(before) + n for p in at[-1] for n in gap}
            at.append({p for p in found if p <= len(self.text) and self.text.startswith(text, p)})
        ends = {p: p + len(texts[-1]) for p in at[-1]}
        for i in range(len(gaps) - 1, -1, -1):
            after: dict[int, int] = {}
            for p in at[i]:
                gap_end = p + len(texts[i])
                n = next((n for n in gaps[i] if gap_end + n in ends), None)
                if n is not None:
                    after[p] = ends[gap_end + n]
            ends = after
        return ends

    def _nearest(self, texts: list[str], gaps: list[range], source: pymupdf.Rect) -> tuple[int, int] | None:
        """The place of `texts` (see `_spans`) that starts nearest the corner of `source`, not taken by another paragraph."""
        reach = NEAR + source.height
        starts = [i for i in range(len(self.boxes)) if self._distance(i, source) <= reach]
        spans = [(a, b) for a, b in self._spans(texts, gaps, starts).items() if b > a]
        spans = [(a, b) for a, b in spans if not any(a < d and c < b for c, d in self.used)]
        return min(spans, key=lambda s: (self._distance(s[0], source), s[0]), default=None)

    def _cut_after_formula(self, found: tuple[int, int], count: int, source: pymupdf.Rect) -> tuple[int, int]:
        """`found` ends with a formula of at most `count` characters. BabelDOC draws some of them as curves, so the last ones may already
        belong to the next paragraph: keep those on the line where the formula starts, or inside the source box."""
        start, end = found
        first = max(start + 1, end - count)
        for i in range(first, end):
            _, y0, _, y1 = self.boxes[i - 1]
            _, top, _, bottom = self.boxes[i]
            if (top > y1 or bottom < y0) and (top + bottom) / 2 > source.y1:
                return start, i
        return found

    def _find(self, wanted: Wanted) -> tuple[int, int] | None:
        texts = [_squeeze(t) for t in wanted.texts]
        if not any(texts):
            return None
        # a formula up to the next text is as short as possible; one with no text after it as long as BabelDOC reported
        gaps = [range(n + FORMULA_SLACK + 1) if t else range(n, -1, -1) for n, t in zip(wanted.formulas, texts[1:], strict=True)]
        found = self._nearest(texts, gaps, wanted.source)
        if found is not None and wanted.formulas and not texts[-1]:
            return self._cut_after_formula(found, wanted.formulas[-1], wanted.source)
        if found is None:  # a symbol no font has is not drawn: look for the longest run without such symbols, then add what surrounds it
            drawn = set(self.text)
            joined = "".join(texts)
            pieces = re.split("|".join(map(re.escape, sorted({c for c in joined if c not in drawn}))) or "(?!)", joined)
            piece = max(pieces, key=len)
            if len(piece) >= MIN_PIECE:
                pieces = [p for p in pieces if p]
                found = self._nearest(pieces, [range(3)] * (len(pieces) - 1), wanted.source)
        return found

    def locate(self, wanted: Wanted) -> pymupdf.Rect | None:
        """The rectangle around the characters of the paragraph; None when it is not found."""
        found = self._find(wanted)
        if found is None:
            return None
        self.used.append(found)
        boxes = self.boxes[found[0] : found[1]]
        bottom = max(y1 + DESCENT * (y1 - y0) for _, y0, _, y1 in boxes)
        return pymupdf.Rect(min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), bottom)
