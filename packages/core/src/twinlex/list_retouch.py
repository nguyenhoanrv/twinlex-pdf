"""Redraw a numbered list whose items BabelDOC shrank.

BabelDOC gives each item of a list (cut apart by layout_split.py) a box as wide as its English line, so a longer Vietnamese item comes
out in a smaller font than its neighbours, with free space to its right. When that happens to one item, the whole list is drawn again:
each number and each text where the source has them, at the source size, widened to the right. One size for the list, shrunk at most to
`MIN_SCALE`. Kept only when no other word of the page is lost or drawn over.
"""

import re
from dataclasses import dataclass, field
from typing import cast

import pymupdf

from . import resource_path
from .layout_split import COLUMN_TOLERANCE, MARKER_RE, Line, item_starts, lines_of
from .page_swap import transplant
from .paragraph_retouch import (
    BOLD_NAME_RE,
    ITALIC_NAME_RE,
    MATH_NAME_RE,
    MIN_SCALE,
    SERIF_NAME_RE,
    Edit,
    _copy_of,
    _dominant,
    _obstacles,
    _safe,
    _spans,
    _unrotated,
    _width,
    _words,
    to_box,
    to_rect,
)
from .tocpage.render import FONT_FILES

UNEVEN = 0.95  # a list with an item drawn below 95% of its source size is redrawn
LEADER_END_RE = re.compile(r"(?:\.\s*|…){3,}\s*(\d{1,4})$")  # "Title ........ 06"
LEADER_ONLY_RE = re.compile(r"[.…\s]*\d{1,4}")


@dataclass
class Item:
    record: dict
    line: Line  # the source line
    page: str = ""  # the page number a contents line ends with, after its dot leader
    end: float = 0.0  # where that number ends in the source
    extra: list[dict] = field(default_factory=list)  # records holding only that leader and number


def _one_line_items(src_page: pymupdf.Page, records: list[dict]) -> list[Item]:
    words = cast(list[tuple], src_page.get_text("words"))
    found: list[Item] = []
    leaders = [r for r in records if LEADER_ONLY_RE.fullmatch(r.get("src_text", ""))]
    for rec in records:
        if rec.get("kind") != "body" or rec.get("layout_label") == "title" or rec in leaders:
            continue
        rect = to_rect(src_page, rec["src_box"]) + (-1, -1, 1, 1)
        lines = lines_of([w for w in words if rect.contains(pymupdf.Point((w[0] + w[2]) / 2, (w[1] + w[3]) / 2))])
        if len(lines) == 1:
            found.append(Item(rec, lines[0]))
    for item in found:
        middle = lambda y0, y1, line=item.line: line.y0 < (y0 + y1) / 2 < line.y1  # noqa: E731
        row = sorted((w for w in words if middle(w[1], w[3]) and w[0] >= item.line.x0 - 1), key=lambda w: w[0])
        match = LEADER_END_RE.search(" ".join(str(w[4]) for w in row))
        if match:
            item.page, item.end = match[1], max(w[2] for w in row)
            item.extra = [r for r in leaders if middle(*(to_rect(src_page, r["src_box"])[i] for i in (1, 3)))]
    return found


def _column(item: Item) -> float:
    return item.line.words[1][0]


def _number(item: Item) -> int:
    """The number an item of `numbered` starts with."""
    return int(item.line.words[0][2].strip("()."))


def lists_of(src_page: pymupdf.Page, records: list[dict]) -> list[list[Item]]:
    """The numbered lists of the page whose items are one line each, with the unnumbered lines between them."""
    items = _one_line_items(src_page, records)
    numbered = sorted(
        (i for i in items if len(i.line.words) > 1 and MARKER_RE.fullmatch(i.line.words[0][2])),
        key=lambda i: (round(_column(i)), i.line.y0),
    )
    starts = item_starts([i.line for i in numbered])
    runs: list[list[Item]] = []
    for index, item in enumerate(numbered):
        if index not in starts:
            continue
        last = runs[-1][-1] if runs else None
        follows = last and abs(_column(item) - _column(last)) <= COLUMN_TOLERANCE
        if last and follows and _number(item) == _number(last) + 1:
            runs[-1].append(item)
        else:
            runs.append([item])
    for run in runs:
        column, top, bottom = _column(run[0]), run[0].line.y0, run[-1].line.y1
        height = run[-1].line.y1 - run[-1].line.y0
        run += [
            i
            for i in items
            if i not in numbered and abs(i.line.x0 - column) <= COLUMN_TOLERANCE and top < i.line.y0 < bottom + 1.5 * height
        ]
    return runs


@dataclass
class Run:
    """One piece of an item: drawn at `x` in `font`."""

    x: float
    text: str
    bold: bool
    color: tuple[float, float, float]
    end: float = 0.0  # when set, the piece ends here (numbers aligned to the right)


@dataclass
class Plan:
    rects: list[pymupdf.Rect]  # where BabelDOC drew the item
    baseline: float
    size: float  # of the source
    serif: bool
    runs: list[Run]
    right: float = 0.0
    page: str = ""
    end: float = 0.0


def _bold(span: dict) -> bool:
    return bool(span["flags"] & 16) or bool(BOLD_NAME_RE.search(span["font"]))


def _rgb(c: int) -> tuple[float, float, float]:
    return (c >> 16 & 255) / 255, (c >> 8 & 255) / 255, (c & 255) / 255


def _plan(out_page: pymupdf.Page, src_page: pymupdf.Page, item: Item, right_aligned: bool) -> Plan | None:
    """What to draw for `item`; None when it has parts a plain font cannot show, or its number did not survive the translation."""
    spans = _spans(src_page, to_rect(src_page, item.record["src_box"]))
    rects = [to_rect(out_page, b) for r in (item.record, *item.extra) for b in r["dst_boxes"]]
    drawn = [s for r in rects for s in _spans(out_page, r)]
    if not spans or not drawn:
        return None
    # 1: superscript, 2: italic, 8: monospace (a numbered code listing keeps BabelDOC's version)
    if any(s["flags"] & 11 or ITALIC_NAME_RE.search(s["font"]) or MATH_NAME_RE.search(s["font"]) for s in spans):
        return None
    spans.sort(key=lambda s: s["origin"][0])
    first, main = spans[0], max(spans, key=lambda s: len(s["text"].strip()))  # the style of the text, not of the number
    text = item.record["dst_text"].strip()
    if item.page:  # the leader and the number are drawn where the source has them
        text = re.sub(rf"[\s.…]*{item.page}$", "", text).rstrip(" .…")
    number = item.line.words[0][2] if MARKER_RE.fullmatch(item.line.words[0][2]) and len(item.line.words) > 1 else ""
    if number:
        if not text.startswith(number):
            return None
        x0, x1, _ = item.line.words[0]
        runs = [Run(x0, number, _bold(first), _rgb(first["color"]), x1 if right_aligned else 0.0)]
        runs.append(Run(_column(item), text[len(number) :].strip(), _bold(main), _rgb(main["color"])))
    elif _bold(first) and not _bold(main) and first["text"].strip().endswith(":") and ":" in text:  # "Extra: ..."
        label, rest = text.split(":", 1)
        runs = [Run(first["origin"][0], label + ":", True, _rgb(first["color"]))]
        runs.append(Run(-1.0, rest.strip(), False, _rgb(main["color"])))  # -1: right after the label
    else:
        runs = [Run(first["origin"][0], text, _bold(main), _rgb(main["color"]))]
    serif = (bool(main["flags"] & 4) or bool(SERIF_NAME_RE.search(main["font"]))) and "sans" not in main["font"].lower()
    return Plan(rects, main["origin"][1], main["size"], serif, runs, page=item.page, end=item.end)


def _fonts(serif: bool, bold: bool) -> tuple[str, str]:
    """(name in the PDF, file)."""
    return "twL" + ("S" if serif else "N") + ("B" if bold else "R"), str(resource_path("data", "fonts", FONT_FILES[(serif, bold)]))


def _placed(plan: Plan, size: float, fonts: dict) -> list[tuple[Run, float, float]]:
    """(piece, x, width) at font size `size`."""
    out: list[tuple[Run, float, float]] = []
    for run in plan.runs:
        width = _width(fonts[(plan.serif, run.bold)], run.text, size)
        x = run.x if run.x >= 0 else out[-1][1] + out[-1][2] + 0.25 * size
        out.append((run, run.end - width if run.end else x, width))
    return out


def _tail(plan: Plan, size: float, fonts: dict) -> float:
    """Room a contents line needs after its text: a short leader and the page number."""
    return _width(fonts[(plan.serif, False)], f" ... {plan.page}", size) if plan.page else 0.0


def _draw_leader(out_page: pymupdf.Page, plan: Plan, size: float, after: float, fonts: dict) -> float:
    """Dots from x = `after` to the page number, which ends where the source's does; returns that end."""
    name, file = _fonts(plan.serif, False)
    out_page.insert_font(fontname=name, fontfile=file)
    font, color = fonts[(plan.serif, False)], plan.runs[-1].color
    number = plan.end - _width(font, plan.page, size)
    dots = "." * int((number - after - 0.6 * size) / _width(font, ".", size))
    if dots:
        out_page.insert_text(
            (number - 0.3 * size - _width(font, dots, size), plan.baseline), dots, fontname=name, fontsize=size, color=color
        )
    out_page.insert_text((number, plan.baseline), plan.page, fontname=name, fontsize=size, color=color)
    return plan.end


def _redraw(out_page: pymupdf.Page, src_page: pymupdf.Page, items: list[Item]) -> list[Edit] | None:
    """Draws one list again on `out_page`; None when it is even already, or cannot be drawn better."""
    marks = [i.line.words[0] for i in items if MARKER_RE.fullmatch(i.line.words[0][2])]
    right_aligned = max(m[1] for m in marks) - min(m[1] for m in marks) < max(m[0] for m in marks) - min(m[0] for m in marks)
    plans = [_plan(out_page, src_page, item, right_aligned) for item in items]
    if any(p is None for p in plans):
        return None
    sizes = [_dominant([s for r in p.rects for s in _spans(out_page, r)])["size"] / p.size for p in plans if p]
    if min(sizes) >= UNEVEN and not any(p.page for p in plans if p):
        return None
    styles = {(p.serif, bold) for p in plans if p for bold in [False, *(run.bold for run in p.runs)]}
    fonts = {style: pymupdf.Font(fontfile=_fonts(*style)[1]) for style in styles}
    own = [r for p in plans if p for r in p.rects]
    others = _obstacles(out_page, own)
    page = _unrotated(out_page)
    margin = page.x1 - (min(i.line.x0 for i in items) - page.x0)
    for plan in plans:
        assert plan is not None
        low, high = plan.baseline + 0.2 * plan.size, plan.baseline - 0.8 * plan.size
        blocking = [r.x0 - 2 for r in others if r.y1 > high and r.y0 < low and r.x0 > plan.runs[0].x + 1]
        plan.right = min([plan.end or margin, *blocking])
    for step in range(int((1 - MIN_SCALE) / 0.04) + 1):
        scale = 1 - step * 0.04
        if all(x + w + _tail(p, p.size * scale, fonts) <= p.right for p in plans if p for _, x, w in _placed(p, p.size * scale, fonts)):
            break
    else:
        return None
    if scale <= min(sizes) and not any(p.page for p in plans if p):
        return None
    for r in own:
        out_page.add_redact_annot(r, fill=False)  # pyright: ignore[reportArgumentType] - pymupdf takes fill=False for no fill
    out_page.apply_redactions(images=pymupdf.PDF_REDACT_IMAGE_NONE, graphics=pymupdf.PDF_REDACT_LINE_ART_NONE)  # pyright: ignore[reportAttributeAccessIssue] - pymupdf re-exports its C constants at runtime
    edits = []
    for plan in plans:
        assert plan is not None
        size = plan.size * scale
        placed = _placed(plan, size, fonts)
        for run, x, _ in placed:
            name, file = _fonts(plan.serif, run.bold)
            out_page.insert_font(fontname=name, fontfile=file)
            out_page.insert_text((x, plan.baseline), run.text, fontname=name, fontsize=size, color=run.color)
        right = max(x + w for _, x, w in placed)
        if plan.page:
            right = _draw_leader(out_page, plan, size, right, fonts)
        drawn = pymupdf.Rect(placed[0][1], plan.baseline - 0.8 * size, right, plan.baseline + 0.2 * size)
        edits.append(Edit(plan.rects, plan.rects, drawn, [], to_box(out_page, drawn)))
    return edits


def fix_lists(mono: pymupdf.Document, src: pymupdf.Document, index: int, page_records: list[dict], report: dict) -> bool:
    """Evens out the lists of page `index` of `mono`, updates the boxes of their records and `report`; returns whether the page changed."""
    lists = lists_of(src[index], page_records)
    if not lists:
        return False
    current = pymupdf.open()
    current.insert_pdf(mono, from_page=index, to_page=index, links=False, annots=False)
    changed = False
    for items in lists:
        trial = _copy_of(current)
        before = _words(current[0])
        edits = _redraw(trial[0], src[index], items)
        if edits and _safe(before, _words(trial[0]), edits):
            current, trial = trial, current
            changed = True
            for item, edit in zip(items, edits):
                for record in (item.record, *item.extra):
                    record["dst_boxes"] = [edit.box]
                report.setdefault("lists", []).append(item.record["page"])
        elif edits:
            report["skipped"].append(index + 1)
        trial.close()
    if changed:
        transplant(mono, current, 0, index)
    current.close()
    return changed
