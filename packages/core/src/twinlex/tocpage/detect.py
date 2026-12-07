"""Detect contents pages (and lists of figures and tables) from the text positions on the source page.

BabelDOC merges every line of a "plain text" block into one paragraph, so a contents page gets laid out again as prose. Here we
read the text positions themselves: each page is split into "cells" (runs of adjacent text separated by large gaps), cells are
grouped into rows, and rows are assembled into entries of the form [section number] title [page number]. A page is a contents
page when almost every row has that form and the page numbers increase from top to bottom.
"""

import math
import re
import statistics
import unicodedata
from dataclasses import dataclass, field
from typing import cast

import regex

from ..cjk import HAN, KANA, has_cjk, is_cjk

MERGE_GAP = (
    0.9  # runs on one row closer than this (relative to font size) are one cell; title-to-page-number gaps are usually 1.5 em or more
)
PAGE_GAP = 0.5  # a span that is only a page number starts its own cell after a gap wider than this (word spaces are about 0.3 em)
ROW_TOLERANCE = 0.5  # two cells are on one row when their baselines differ by less than this (relative to font size)
HANGING_INDENT = 4.0  # Japanese contents: an entry's continuation line may sit up to this many em left of its first line
CONTINUATION_PITCH = 1.8  # the continuation line of a wrapped title is less than this below the previous line (relative to font size)
MIN_ENTRIES = 6
COLUMN_START = 0.5  # a right column starts in the right half of the page with a section number or title (not a page number)
MAX_HEADING_SHARE = 0.25  # heading rows (without page number) may be at most this share of the entries
TITLED_HEADING_SHARE = 0.5  # a page titled "Contents" may group a few entries under each chapter heading
MONOTONIC_SHARE = 0.9
OCR_MONOTONIC_SHARE = 0.75  # the OCR text layer misreads a few page numbers
MARGIN_BAND = 0.1  # rows inside this band (relative to page height) at the top or bottom of the page are running heads/feet
ALIGNED_SPREAD = 3.0  # page numbers are right-aligned when their right edges differ by less than this (pt)

NUMBER_RE = re.compile(
    r"^(?:第\d{1,3}[章節編部]|(?:[A-Z]|\d{1,3})(?:[.\-–,:]\d{1,3})*[.,]?)$"
)  # 1, 1.1, A.1, 第3章; OCR often reads "3.1" as "3-1" or "3,1"; matched after NFKC (full-width digits: ４.５)
PAGE_RE = re.compile(r"^(?:\d{1,4}|[ivxlcdm]{1,8}|[IVXLCDM]{1,8}|[A-Z]{1,2}[-–.]?\d{1,4})$")  # 23, xv, A-1
APPENDIX_PAGE_RE = re.compile(r"^([A-Z]{1,2})[-–.]?(\d{1,4})$")
TITLE_RE = re.compile(
    r"\b(?:contents|table of contents|list of (?:figures|tables|algorithms|illustrations|exercises))\b|目\s*次|図\s*目次|表\s*目次", re.I
)
SHORT_ENTRIES = 3  # a page titled "Contents" or "List of Figures" only needs this many entries
NEIGHBOR_ENTRIES = 2  # a page next to an already detected contents page (a short last page) only needs this many entries
SERIF_HINTS = (
    "times",
    "garamond",
    "palatino",
    "pagella",
    "georgia",
    "minion",
    "charter",
    "bookman",
    "century",
    "cambria",
    "roman",
    "cmr",
    "cmbx",
    "cmti",
    "cmsl",
    "lmroman",
    "glyphless",
)  # glyphless: the OCR text layer font; books are usually serif
LOOSE_NUMBER_RE = re.compile(
    r"^(?=.*\d)[0-9A-Za-z.\-,:]{1,5}$"
)  # a section number misread by OCR ("4.1" as "4a"): accepted when the row has a section number, a title and a page number
LETTERS_RE = re.compile(r"[^\W\d_]{2,}")
ALNUM_RE = regex.compile(rf"[0-9A-Za-z\u00c0-\u1ef9{HAN}{KANA}]")
LEADER_RE = re.compile(r"^[.…‥·・\s]{3,}$")  # a cell made only of leader dots (… ‥ ・ are the leader dots of Japanese PDFs)
DOTRUN_RE = re.compile(r"[.…‥·・](?:[.…‥·・\s]*[.…‥·・])?")  # a run of dots, possibly separated by whitespace
DOT_WORD_RE = re.compile(r"^[.…‥·・]+$")
ROMAN = {"i": 1, "v": 5, "x": 10, "l": 50, "c": 100, "d": 500, "m": 1000}


@dataclass(frozen=True)
class Frame:
    """Deskewed coordinate frame of a scanned page: `angle` is the text line direction (rad, y axis pointing down), rotating
    around (cx, cy). Analysis and layout happen in the straightened frame; only erasing and drawing convert back to page
    coordinates."""

    angle: float = 0.0
    cx: float = 0.0
    cy: float = 0.0

    def to_straight(self, x: float, y: float) -> tuple[float, float]:
        c, s, dx, dy = math.cos(self.angle), math.sin(self.angle), x - self.cx, y - self.cy
        return self.cx + dx * c + dy * s, self.cy - dx * s + dy * c

    def to_page(self, x: float, y: float) -> tuple[float, float]:
        c, s, dx, dy = math.cos(self.angle), math.sin(self.angle), x - self.cx, y - self.cy
        return self.cx + dx * c - dy * s, self.cy + dx * s + dy * c


@dataclass
class Cell:
    text: str
    x0: float
    x1: float
    y0: float
    y1: float
    base: float  # text baseline
    size: float
    serif: bool
    bold: bool
    italic: bool
    color: tuple[float, float, float]
    leader: bool = False  # a cell made only of leader dots between the title and the page number
    vector: bool = False  # the dot leader is a drawing (round dots, a dashed line), not text
    pitch: float = 0.0  # pitch between two dots when measured from a drawing; 0 means derived from text
    radius: float = 0.0  # dot radius when measured from a drawing
    style_len: int = 0  # length of the text run currently deciding the cell's style (the longest run wins)

    @property
    def rect(self) -> tuple[float, float, float, float]:
        return (self.x0, self.y0, self.x1, self.y1)


@dataclass
class Entry:
    """One entry: section number (if any), one or more title lines, page number."""

    number: Cell | None
    lines: list[Cell]
    page: Cell
    leader: Cell | None = None
    limit: float = 0.0  # maximum right edge of the column holding this entry; 0 is the page's right edge
    aligned: bool = False  # the page number is right-aligned in a column with the other entries of that column

    @property
    def title(self) -> str:
        """The lines joined. A line ending with the hyphen of a compound word is joined directly, without adding a space."""
        out = self.lines[0].text.strip()
        for c in self.lines[1:]:
            t = c.text.strip()
            joiner = (
                "" if out.endswith("-") and out[-2:-1].isalpha() and t[:1].islower() or is_cjk(out[-1:]) or is_cjk(t[:1]) else " "
            )  # a join involving Japanese text: no space
            out += joiner + t
        return out


@dataclass
class Heading:
    """A row with only a title (for example "Contents"), no page number."""

    line: Cell
    limit: float = 0.0

    @property
    def title(self) -> str:
        return self.line.text.strip()


@dataclass
class TocPage:
    index: int
    width: float
    height: float
    entries: list[Entry]
    headings: list[Heading]
    aligned: bool  # all columns have right-aligned page numbers; else page numbers follow the title (keeping the `gap` distance)
    gap: float  # gap between title and page number on the source page (median)
    right_limit: float  # maximum right edge of the text (mirroring the left edge of the text area)
    texts: dict[str, str] = field(default_factory=dict)  # translations by `keyed` key
    links: list[dict] = field(default_factory=list)  # the source page's links (get_links), re-added after rebuilding
    frame: Frame = field(default_factory=Frame)  # tilted scanned page: the coordinates of every cell were straightened in this frame

    def keyed(self) -> list[tuple[str, str]]:
        """List of (key, source text) of everything to translate, in reading order."""
        items = [(f"h{i}", h.title) for i, h in enumerate(self.headings)] + [(f"e{i}", e.title) for i, e in enumerate(self.entries)]
        return [(k, t) for k, t in items if LETTERS_RE.search(t)]


def _style(span: dict) -> tuple[bool, bool, bool, tuple[float, float, float]]:
    flags = span.get("flags", 0)
    name = str(span.get("font", "")).lower()
    c = span.get("color", 0)
    color = (((c >> 16) & 255) / 255, ((c >> 8) & 255) / 255, (c & 255) / 255)
    bold = bool(flags & 16) or "bold" in name
    italic = bool(flags & 2) or "ital" in name or "oblique" in name
    serif = bool(flags & 4) or ("sans" not in name and any(k in name for k in SERIF_HINTS))
    return serif, bold, italic, color


def dot_count(text: str) -> int:
    return text.count(".") + text.count("·") + text.count("・") + 2 * text.count("‥") + 3 * text.count("…")


def _pieces(span: dict, words) -> list[tuple[str, float, float, bool]]:
    """Split a text span into pieces (text, x0, x1, is leader). Leader dots embedded in the span (after the title, before the
    page number) are split off using the position of each word."""
    text = span["text"]
    x0, y0, x1, y1 = span["bbox"]
    if LEADER_RE.match(text) and dot_count(text) >= 3:
        return [(text, x0, x1, True)]
    runs = [m for m in DOTRUN_RE.finditer(text) if dot_count(m.group()) >= 3]
    if not runs:
        return [(text, x0, x1, False)]
    m = max(runs, key=lambda r: dot_count(r.group()))
    inside = sorted(
        (w for w in words() if x0 - 0.5 <= (w[0] + w[2]) / 2 <= x1 + 0.5 and y0 - 1 <= (w[1] + w[3]) / 2 <= y1 + 1), key=lambda w: w[0]
    )
    dotted = [i for i, w in enumerate(inside) if DOT_WORD_RE.match(w[4])]
    if not dotted:
        return [(text, x0, x1, False)]
    first, last = dotted[0], dotted[-1]
    out = []
    before, after = text[: m.start()].strip(), text[m.end() :].strip()
    if before:
        out.append((before, x0, max((w[2] for w in inside[:first]), default=x0), False))
    out.append((m.group().strip(), inside[first][0], inside[last][2], True))
    if after:
        out.append((after, min((w[0] for w in inside[last + 1 :]), default=x1), x1, False))
    return out


MAX_TILT = 0.2  # rad (about 11 degrees): text deviating more than this from the page's overall direction is vertical or diagonal, skipped
MIN_SKEW = 0.003  # rad (about 0.17 degrees): anything smaller counts as straight


def page_frame(page) -> Frame:
    """Straightened frame of the page: the median text line direction (scans are often tilted by about 0.2 to 2 degrees)."""
    angles = [
        math.atan2(line["dir"][1], line["dir"][0])
        for b in page.get_text("dict").get("blocks", [])
        if b.get("type") == 0
        for line in b["lines"]
        if len("".join(sp["text"] for sp in line["spans"]).strip()) >= 4 and line["dir"][0] > 0.9
    ]
    angle = statistics.median(angles) if angles else 0.0
    if abs(angle) < MIN_SKEW:
        return Frame(0.0, page.rect.width / 2, page.rect.height / 2)
    return Frame(angle, page.rect.width / 2, page.rect.height / 2)


def _reading_order(spans: list[dict], geo: dict) -> list[dict]:
    """Spans line by line, left to right. A line gathers the spans whose baseline is within ROW_TOLERANCE of its first (highest)
    span, so a raised superscript ("BABOK®") stays between the text around it instead of being sorted into a line of its own."""
    lines: list[list[dict]] = []
    for s in sorted(spans, key=lambda s: geo[id(s)][4]):
        if lines and geo[id(s)][4] - geo[id(lines[-1][0])][4] < ROW_TOLERANCE * max(s["size"], lines[-1][0]["size"]):
            lines[-1].append(s)
        else:
            lines.append([s])
    return [s for line in lines for s in sorted(line, key=lambda s: geo[id(s)][0])]


def _page_after_title(last: Cell, text: str, gap: float, size: float) -> bool:
    """A span holding only a page number, a little wider than a word space after a title: it is the page number column, not
    the end of the title (some books leave less than MERGE_GAP between title and page number)."""
    return gap > PAGE_GAP * size and bool(LETTERS_RE.search(last.text)) and bool(PAGE_RE.match(clean_page(text)))


def read_cells(page, deskew: bool = False) -> list[Cell]:
    """The text cells of the page. `deskew`: scanned page, straightened along the overall text line direction (frame
    `page_frame`); cell coordinates are straightened coordinates."""
    frame = page_frame(page) if deskew else Frame(0.0, page.rect.width / 2, page.rect.height / 2)
    tilted = frame.angle != 0.0
    spans = []
    for block in page.get_text("dict").get("blocks", []):
        if block.get("type") != 0:
            continue
        for line in block["lines"]:
            dx, dy = line.get("dir", (1, 0))
            if tilted:
                if abs(math.atan2(dy, dx) - frame.angle) > MAX_TILT:  # vertical or diagonal text
                    continue
            elif dy != 0:  # vertical text
                continue
            for s in line["spans"]:
                if s["text"].strip() and s["size"] > 1:
                    if deskew and not ALNUM_RE.search(s["text"]) and not (LEADER_RE.match(s["text"]) and dot_count(s["text"]) >= 3):
                        continue  # the OCR text layer often inserts junk characters ("—_", "=.") between title and page number
                    spans.append(s)

    def geometry(s: dict) -> tuple[float, float, float, float, float]:
        """(x0, y0, x1, y1, baseline) in the straightened frame."""
        if not tilted:
            return (*s["bbox"], s["origin"][1])
        ox, oy = frame.to_straight(*s["origin"])
        width = (s["bbox"][2] - s["bbox"][0]) / math.cos(frame.angle)
        return ox, oy - s.get("ascender", 0.9) * s["size"], ox + width, oy - s.get("descender", -0.25) * s["size"], oy

    geo = {id(s): geometry(s) for s in spans}
    spans = _reading_order(spans, geo)
    cache: list = []

    def words():  # words and positions of the whole page, only read when a span needs its leader dots split off
        if not cache:
            cache.append(page.get_text("words"))
        return cache[0]

    cells: list[Cell] = []
    for s in spans:
        x0s, y0s, x1s, y1s, base = geo[id(s)]
        serif, bold, italic, color = _style(s)
        for text, x0, x1, leader in (
            _pieces(s, words) if not tilted else [(s["text"], x0s, x1s, bool(LEADER_RE.match(s["text"]) and dot_count(s["text"]) >= 3))]
        ):
            last = cells[-1] if cells else None
            if (
                last
                and last.leader == leader
                and abs(last.base - base) < ROW_TOLERANCE * max(s["size"], last.size)
                and -0.3 * s["size"] <= x0 - last.x1 < MERGE_GAP * s["size"]
                and not _page_after_title(last, text, x0 - last.x1, s["size"])
            ):
                joiner = (
                    " "
                    if x0 - last.x1 > 0.12 * s["size"]
                    and not last.text.endswith(" ")
                    and not text.startswith(" ")
                    and not (is_cjk(last.text[-1:]) or is_cjk(text[:1]))
                    else ""
                )
                last.text += joiner + text
                last.x1, last.y0, last.y1 = max(last.x1, x1), min(last.y0, y0s), max(last.y1, y1s)
                if len(text.strip()) > last.style_len:  # a few italic/bold characters mixed in do not change the style of the whole title
                    last.serif, last.bold, last.italic, last.color, last.style_len = serif, bold, italic, color, len(text.strip())
                continue
            cells.append(Cell(text, x0, x1, y0s, y1s, base, s["size"], serif, bold, italic, color, leader, style_len=len(text.strip())))
    return cells


def _item_center(item) -> float | None:
    kind = item[0]
    if kind == "c":
        xs = [pt.x for pt in item[1:5]]
    elif kind in ("re", "qu"):
        r = item[1].rect if kind == "qu" else item[1]
        xs = [r.x0, r.x1]
    else:
        return None
    return (min(xs) + max(xs)) / 2


def _dot_centers(d: dict) -> tuple[list[float], float]:
    """x center of each dot in a drawing, and the dot radius. One drawn path may contain a whole row of dots."""
    r = d["rect"]
    if r.width <= 1.5 * r.height + 1e-3 and r.width <= 4:
        return [(r.x0 + r.x1) / 2], min(r.width, r.height) / 2
    xs = sorted(c for c in (_item_center(it) for it in d.get("items", [])) if c is not None)
    clusters: list[list[float]] = []
    for x in xs:  # the curves of one round dot lie close together: merge them
        if clusters and x - clusters[-1][-1] <= max(r.height, 0.3):
            clusters[-1].append(x)
        else:
            clusters.append([x])
    return [sum(c) / len(c) for c in clusters], r.height / 2


def vector_leader(drawings: list[dict], entry: "Entry") -> Cell | None:
    """A drawn dot leader (many small round dots, or one dashed line) between the title and the page number of `entry`."""
    t, p = entry.lines[-1], entry.page
    top, bottom = t.base - 0.5 * t.size, t.base + 0.3 * t.size
    found = [
        d
        for d in drawings
        if d["rect"].y0 >= top - 0.5
        and d["rect"].y1 <= bottom + 0.5
        and d["rect"].x0 >= t.x1 - 0.5
        and d["rect"].x1 <= p.x0 + 0.5
        and d["rect"].height <= 0.5 * t.size + 0.5
    ]
    dashed = [d for d in found if d.get("dashes") not in (None, "", "[] 0") and d["rect"].width >= 2 * t.size]
    if dashed:
        d = dashed[0]
        nums = [float(x) for x in re.findall(r"[\d.]+", d["dashes"].split("]")[0])]
        pitch = sum(nums) if nums and sum(nums) > 0 else 0.0
        radius = float(d.get("width") or 1.0) / 2
        used = [d]
    else:
        used = [d for d in found if d.get("fill") is not None or d.get("color") is not None]
        centers, radii = [], []
        for d in used:
            cs, rad = _dot_centers(d)
            centers += cs
            radii += [rad] * len(cs)
        centers.sort()
        steps = sorted(b - a for a, b in zip(centers, centers[1:]) if b - a > 0.2)
        if len(centers) < 4 or not steps:
            return None
        pitch, radius = steps[len(steps) // 2], statistics.median(radii)
    if pitch <= 0 or radius <= 0 or not used:
        return None
    x0, x1 = min(d["rect"].x0 for d in used), max(d["rect"].x1 for d in used)
    if x1 - x0 < 2 * t.size:
        return None
    color = used[0].get("fill") or used[0].get("color") or (0.0, 0.0, 0.0)
    return Cell(
        "",
        x0,
        x1,
        min(d["rect"].y0 for d in used),
        max(d["rect"].y1 for d in used),
        t.base,
        t.size,
        t.serif,
        t.bold,
        t.italic,
        cast(tuple[float, float, float], tuple(color)),  # RGB: three channels
        True,
        True,
        pitch,
        radius,
    )


def rows_of(cells: list[Cell]) -> list[list[Cell]]:
    rows: list[list[Cell]] = []
    for c in sorted(cells, key=lambda c: (c.base, c.x0)):
        if rows and abs(rows[-1][0].base - c.base) < ROW_TOLERANCE * max(c.size, rows[-1][0].size):
            rows[-1].append(c)
        else:
            rows.append([c])
    return [sorted(r, key=lambda c: c.x0) for r in rows]


def clean_page(text: str) -> str:
    """Page number without trailing punctuation ("7." from OCR)."""
    return unicodedata.normalize("NFKC", text.strip()).rstrip(".,;:")


def page_value(text: str) -> int | None:
    """Value used to compare page number order: Roman numerals (front matter) come before every Arabic number."""
    if text.isdigit():
        return int(text)
    m = APPENDIX_PAGE_RE.match(text)
    if m:  # appendix pages (A-1, B-4) come after every Arabic number, by letter then by number
        return 100000 * (ord(m.group(1)[0]) - 64) + int(m.group(2))
    s = text.lower()
    if not all(ch in ROMAN for ch in s):
        return None
    total = 0
    for i, ch in enumerate(s):
        v = ROMAN[ch]
        total += -v if i + 1 < len(s) and ROMAN[s[i + 1]] > v else v
    return total - 10000


def _parse_row(row: list[Cell], tolerant: bool = False) -> tuple[str, Cell | None, Cell | None, Cell | None, Cell | None]:
    """(kind, section number, title cell, page number, dot leader). Kind: entry | title | folio | bad.
    `tolerant` (OCR text layer): the section number is any short cell before the title when the row has all three parts, because
    OCR often reads "1.2" as "Ie"."""
    leader = next((c for c in row if c.leader), None)
    cells = [c for c in row if not c.leader]
    if leader and len(cells) < 2:
        return "bad", None, None, None, None
    page = None
    if len(cells) >= 2 and (
        PAGE_RE.match(clean_page(cells[-1].text)) or (tolerant and len(cells) >= 3 and len(cells[-1].text.strip()) <= 4)
    ):
        page = cells.pop()
    number = None
    if len(cells) >= 2 and (
        NUMBER_RE.match(unicodedata.normalize("NFKC", cells[0].text.strip()))
        or (
            page is not None
            and len(cells) == 2
            and (LOOSE_NUMBER_RE.match(cells[0].text.strip()) or (tolerant and len(cells[0].text.strip()) <= 4))
        )
    ):
        number = cells.pop(0)
    if not cells and page is not None and number is None:
        return "folio", None, None, None, None
    if len(cells) != 1 or not LETTERS_RE.search(cells[0].text):
        return (
            ("folio", None, None, None, None) if len(row) == 1 and PAGE_RE.match(row[0].text.strip()) else ("bad", None, None, None, None)
        )
    return ("entry" if page else "title"), number, cells[0], page, leader


def _columns(cells: list[Cell], width: float) -> list[tuple[list[Cell], float]]:
    """The page's columns: [(cells in the column, maximum right edge)]. Two columns when many rows have two or more cells in the
    right half (section number and title, or title and page number); a one-column contents page only has page numbers in the
    right half."""
    left_margin = min(c.x0 for c in cells)
    mid = COLUMN_START * width
    by_row: dict[int, list[Cell]] = {}
    for c in cells:
        if c.x0 >= mid and not c.leader:
            by_row.setdefault(round(c.base), []).append(c)
    starts = [min(c.x0 for c in row) for row in by_row.values() if len(row) >= 2]
    if len(starts) >= 4:
        boundary = min(starts) - 1
        left = [c for c in cells if c.x0 < boundary]
        right = [c for c in cells if c.x0 >= boundary]
        if left and right:
            return [(left, boundary - 6), (right, _right_limit(right, width, left_margin))]
    return [(cells, _right_limit(cells, width, left_margin))]


def _right_limit(cells: list[Cell], width: float, left_margin: float) -> float:
    """Maximum right edge of the text: mirrors the left margin. Japanese contents pages (Word) put page numbers outside the
    mirrored margin, so with CJK text the limit is never narrower than the actual text; English keeps the mirrored edge (a
    right-aligned running head must not overlap page numbers)."""
    limit = width - left_margin
    return max(limit, max(c.x1 for c in cells)) if any(has_cjk(c.text) for c in cells) else limit


def _scan(cells: list[Cell], page, limit: float, tolerant: bool = False):
    """Walk the rows of a column: (entries, headings, running heads/feet, number of unparseable rows)."""
    entries: list[Entry] = []
    headings: list[Heading] = []
    running: list[Heading] = []  # running heads and feet: translate the text, keep the page number next to it
    pending: list[tuple[Cell | None, Cell]] = []  # title-only rows waiting for a continuation line or a page number
    top_entries: list[Entry] = []  # numbered entries inside the top band: kept when their section number lines up with the entries below
    bad = 0

    def flush():
        for _, line in pending:
            headings.append(Heading(line, limit))
        pending.clear()

    def near(prev: Cell, nxt: Cell) -> bool:
        if not 0 < nxt.base - prev.base <= CONTINUATION_PITCH * max(prev.size, nxt.size) or TITLE_RE.fullmatch(prev.text.strip()):
            return False  # the page title ("Contents", "目次") stands alone, it is not the first line of an entry
        if nxt.x0 >= prev.x0 - 1:
            return True
        # Japanese contents: a continuation line returns to the parent level's left margin, so it can sit a few em left of the
        # first line (indentation by level)
        return (has_cjk(prev.text) or has_cjk(nxt.text)) and prev.x0 - nxt.x0 <= HANGING_INDENT * prev.size

    for row in rows_of(cells):
        kind, number, title, page_cell, leader = _parse_row(row, tolerant)
        top = row[0].base < MARGIN_BAND * page.rect.height
        bottom = row[0].base > (1 - MARGIN_BAND) * page.rect.height and kind != "entry"  # a page's last entry may sit near the bottom band
        if top and kind == "entry" and number is not None:
            flush()
            top_entries.append(Entry(number, [cast(Cell, title)], cast(Cell, page_cell), leader, limit))
            continue
        if top or bottom:
            flush()
            running += [Heading(c, limit) for c in row if LETTERS_RE.search(c.text) and not PAGE_RE.match(c.text.strip())]
            continue
        if kind == "folio":
            continue
        if kind == "bad":
            flush()
            bad += 1
            continue
        # what is left is an "entry" or a "title" row: it has its title cell, and an "entry" its page cell (`_parse_row`)
        title = cast(Cell, title)
        if pending and number is None and near(pending[-1][1], title):
            if kind == "entry":
                entries.append(Entry(pending[0][0], [t for _, t in pending] + [title], cast(Cell, page_cell), leader, limit))
                pending.clear()
            else:
                pending.append((None, title))
            continue
        flush()
        if kind == "entry":
            entries.append(Entry(number, [title], cast(Cell, page_cell), leader, limit))
        else:
            pending.append((number, title))
    flush()
    # a contents page filling the whole page starts inside the top band; a running head never has a section number in the
    # entries' number column
    columns = [e.number.x0 for e in entries if e.number is not None]
    kept = [e for e in top_entries if any(abs(cast(Cell, e.number).x0 - x) <= 1 for x in columns)]
    running += [Heading(c, limit) for e in top_entries if e not in kept for c in e.lines]
    return kept + entries, headings, running, bad


def parse_page(page, index: int, min_entries: int | None = None, deskew: bool = False) -> TocPage | None:
    """TocPage if the page is a contents page, otherwise None. `min_entries` lowers the entry threshold (a page next to an
    already detected contents page). `deskew`: scanned page (OCR text layer), straightened along the overall text line
    direction."""
    cells = read_cells(page, deskew)
    if len(cells) < 4:
        return None
    entries: list[Entry] = []
    headings: list[Heading] = []
    running: list[Heading] = []
    bad = 0
    columns = _columns(cells, page.rect.width)
    for col_cells, limit in columns:
        e, h, r, b = _scan(col_cells, page, limit, deskew)
        col_aligned = len(e) >= 4 and max(x.page.x1 for x in e) - min(x.page.x1 for x in e) <= ALIGNED_SPREAD
        for x in e:
            x.aligned = col_aligned
        entries += e
        headings += h
        running += r
        bad += b

    titled = any(TITLE_RE.search(h.title) for h in headings + running)
    need = min_entries or (SHORT_ENTRIES if titled else MIN_ENTRIES)
    if (
        bad > max(1, len(entries) // (4 if deskew else 10))
        or len(entries) < need
        or len(headings) > max(3, (TITLED_HEADING_SHARE if titled else MAX_HEADING_SHARE) * len(entries))
    ):
        return None
    values = [page_value(clean_page(e.page.text)) for e in entries]
    if deskew:  # OCR misreads a few page numbers: drop the unreadable ones instead of rejecting the whole page
        values = [v for v in values if v is not None]
    if any(v is None for v in values) or len(values) < need:
        return None
    steps = list(zip(values, values[1:]))
    if sum(b >= a for a, b in steps) < (OCR_MONOTONIC_SHARE if deskew else MONOTONIC_SHARE) * len(steps) or len(set(values)) < min(
        3, len(entries)
    ):
        return None

    headings += running
    frame = page_frame(page) if deskew else Frame()
    if frame.angle == 0.0 and any(e.leader is None for e in entries):
        drawings = page.get_drawings()
        for e in entries:
            if e.leader is None:
                e.leader = vector_leader(drawings, e)
    gap = statistics.median(e.page.x0 - e.lines[-1].x1 for e in entries)
    return TocPage(
        index,
        page.rect.width,
        page.rect.height,
        entries,
        headings,
        all(e.aligned for e in entries),
        max(gap, 2.0),
        columns[-1][1],
        frame=frame,
    )
