"""Cuts a box of the layout model into the separate texts it holds.

A PDF stores no paragraphs: BabelDOC makes one out of each box of its layout model, and reflows it. When the box holds a numbered list,
the items run together into one block of prose; when it holds a chapter number over its title, they become "05RESEARCH". Both are cut here,
before BabelDOC reads the boxes, only where the page itself shows the line breaks are meant:

- a list: at least `MIN_ITEMS` lines starting with consecutive numbers, their text in one column. In such a box, a line without a number
  also starts its own text when the line above ended although the first word still fitted on it.
- a title: a first line that is only a number, above a line that is not.

Prose is left alone: a line of a paragraph that happens to start with a number is not followed by the next two numbers in the same column.
"""

import re
from dataclasses import dataclass

LIST_LABELS = {"plain text"}
TITLE_LABELS = {"title"}
MIN_ITEMS = 3
MARKER_RE = re.compile(r"\(?(\d{1,3})[.)]?")
BARE_NUMBER_RE = re.compile(r"\d{1,3}\.?")
COLUMN_TOLERANCE = 3.0  # points
SAME_AREA = 0.8


@dataclass
class Line:
    x0: float
    y0: float
    x1: float
    y1: float
    words: list[tuple[float, float, str]]  # (x0, x1, text), left to right


def lines_of(words: list[tuple]) -> list[Line]:
    """The visual lines of PyMuPDF `words`, top to bottom."""
    lines: list[Line] = []
    for x0, y0, x1, y1, text, *_ in sorted(words, key=lambda w: ((w[1] + w[3]) / 2, w[0])):
        line = lines[-1] if lines else None
        if line is None or (y0 + y1) / 2 > line.y1 - (line.y1 - line.y0) / 4:
            lines.append(Line(x0, y0, x1, y1, [(x0, x1, text)]))
            continue
        line.x0, line.y0, line.x1, line.y1 = min(line.x0, x0), min(line.y0, y0), max(line.x1, x1), max(line.y1, y1)
        line.words.append((x0, x1, text))
    for line in lines:
        line.words.sort()
    return lines


def item_starts(lines: list[Line]) -> set[int]:
    """Indexes of the lines that start an item of a numbered list."""
    numbered = []  # (index, number, left edge of the text after the number)
    for i, line in enumerate(lines):
        match = MARKER_RE.fullmatch(line.words[0][2]) if len(line.words) > 1 else None
        if match:
            numbered.append((i, int(match[1]), line.words[1][0]))
    starts: set[int] = set()
    run: list[tuple[int, int, float]] = []
    for item in [*numbered, None]:
        if item and run and item[1] == run[-1][1] + 1 and abs(item[2] - run[-1][2]) <= COLUMN_TOLERANCE:
            run.append(item)
            continue
        if len(run) >= MIN_ITEMS:
            starts.update(i for i, _, _ in run)
        run = [item] if item else []
    return starts


def _ended_early(above: Line, line: Line, right: float) -> bool:
    """True when the first word of `line` still fitted at the end of `above`, with a line height to spare."""
    x0, x1, text = line.words[0]
    return not text[0].islower() and right - above.x1 > (x1 - x0) + (above.y1 - above.y0)


def _cuts(label: str, lines: list[Line], right: float) -> list[int]:
    """Indexes of the lines that begin a new text, the first line not included."""
    if label in TITLE_LABELS:
        number_first = len(lines) > 1 and len(lines[0].words) == 1 and BARE_NUMBER_RE.fullmatch(lines[0].words[0][2])
        return [1] if number_first and not BARE_NUMBER_RE.fullmatch(lines[1].words[0][2]) else []
    if label not in LIST_LABELS:
        return []
    starts = item_starts(lines)
    if not starts:
        return []
    first = min(starts)
    return [i for i in range(1, len(lines)) if i in starts or (i > first and _ended_early(lines[i - 1], lines[i], right))]


def split_box(label: str, box: tuple[float, float, float, float], words: list[tuple]) -> list[tuple[float, float, float, float]]:
    """The boxes `box` is cut into, top to bottom; empty when it holds one text. `words` are the PyMuPDF words of the page."""
    left, top, right, bottom = box
    inside = [w for w in words if left <= (w[0] + w[2]) / 2 <= right and top <= (w[1] + w[3]) / 2 <= bottom]
    lines = lines_of(inside)
    right = max([right, *(line.x1 for line in lines)])
    cuts = _cuts(label, lines, right)
    if not cuts:
        return []
    bounds = [0, *cuts, len(lines)]
    # neighbours meet halfway between their lines, so that no character falls into two boxes
    edges = [min(top, lines[0].y0), *((lines[i - 1].y1 + lines[i].y0) / 2 for i in cuts), max(bottom, lines[-1].y1)]
    return [(min(line.x0 for line in lines[a:b]) - 1, edges[n], right, edges[n + 1]) for n, (a, b) in enumerate(zip(bounds, bounds[1:]))]


def _same_area(a, b) -> bool:
    """True when two boxes of the model cover nearly the same area (intersection over union)."""
    ax0, ay0, ax1, ay1 = (float(v) for v in a)
    bx0, by0, bx1, by1 = (float(v) for v in b)
    overlap = max(0.0, min(ax1, bx1) - max(ax0, bx0)) * max(0.0, min(ay1, by1) - max(ay0, by0))
    union = (ax1 - ax0) * (ay1 - ay0) + (bx1 - bx0) * (by1 - by0) - overlap
    return union > 0 and overlap / union >= SAME_AREA


def split_result(result, page) -> int:
    """Cuts the boxes of the layout answer `result` for the PyMuPDF `page`, in place; returns how many were cut."""
    if page.rotation:  # the boxes are of the page as shown, the words are not
        return 0
    words = None
    boxes, cut = [], []
    for box in result.boxes:
        label = result.names[int(box.cls)]
        parts = []
        if label in LIST_LABELS | TITLE_LABELS:
            words = page.get_text("words") if words is None else words
            left, top, right, bottom = (float(v) for v in box.xyxy)
            parts = split_box(label, (left, top, right, bottom), words)
        if not parts:
            boxes.append(box)
            continue
        cut.append(box)
        for part in parts:
            xyxy = box.xyxy.copy()
            xyxy[:] = part
            boxes.append(type(box)(xyxy=xyxy, conf=box.conf, cls=box.cls))
    # the model may give one area twice, under two labels: the copy left whole would gather the items again
    kept = [b for b in boxes if not any(_same_area(b.xyxy, c.xyxy) for c in cut)]
    result.boxes[:] = kept
    return len(cut)
