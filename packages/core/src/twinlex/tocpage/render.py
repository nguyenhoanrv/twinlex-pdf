"""Redraw a contents page in Vietnamese at the exact column positions of the source page, then swap it into the output PDFs.

The source page is copied into a temporary document; entry titles (and page numbers when they must move) have their text erased
and are redrawn with the Noto fonts, while section numbers and everything else stay as they are. Dot leaders (text or vector
drawings) are erased and redrawn as round dots with the same pitch. When a Vietnamese title is longer, the page number moves
along (contents styles where the page number follows the title) or the title shrinks/wraps to fit (right-aligned page numbers).
The output PDF takes the redrawn page's content. The page objects stay, so outline entries and links pointing at them stay valid.
"""

import logging
import math
import os
from dataclasses import dataclass, field, replace
from pathlib import Path

import pymupdf

from .. import resource_path
from ..page_swap import clean_links, replace_links, transplant
from . import scan
from .detect import Cell, Entry, Heading, TocPage, dot_count

log = logging.getLogger(__name__)

FONT_FILES = {
    (True, False): "NotoSerif-Regular.ttf",
    (True, True): "NotoSerif-Bold.ttf",
    (False, False): "NotoSans-Regular.ttf",
    (False, True): "NotoSans-Bold.ttf",
}
SHRINK_STEPS = (1.0, 0.96, 0.92, 0.88, 0.84, 0.80, 0.76, 0.72, 0.68)  # entry titles shrink down to at most 68% of the original size
MIN_GAP = 0.8  # minimum gap between entry title and page number, relative to font size
SLANT = 0.2  # fake slant for italics (the bundled Noto has no italic variant)
ROTATE_SIGN = -1  # sign of the text rotation angle in pymupdf.Matrix relative to the page's line direction (checked by a test)


class Fonts:
    """Noto fonts for one page: measure text and register them on the page when drawing."""

    def __init__(self):
        self._fonts: dict[tuple[bool, bool], pymupdf.Font] = {}

    def get(self, cell: Cell) -> pymupdf.Font:
        key = (cell.serif, cell.bold)
        if key not in self._fonts:
            self._fonts[key] = pymupdf.Font(fontfile=str(resource_path("data", "fonts", FONT_FILES[key])))
        return self._fonts[key]

    def supports(self, cell: Cell, text: str) -> bool:
        """The Noto font can draw every character of `text` (Noto lacks ∇ ∂ ∞ ≤ ≥ ∈ ∑ ∫ √ →)."""
        font = self.get(cell)
        return all(c.isspace() or font.has_glyph(ord(c)) for c in text)

    @staticmethod
    def name(cell: Cell) -> str:
        return "nt" + ("S" if cell.serif else "N") + ("B" if cell.bold else "R")

    def register(self, page, cell: Cell) -> str:
        name = self.name(cell)
        page.insert_font(fontname=name, fontfile=str(resource_path("data", "fonts", FONT_FILES[(cell.serif, cell.bold)])))
        return name


@dataclass
class Run:
    text: str
    x: float
    base: float
    size: float
    cell: Cell  # source of the text style (font, italic, color)


@dataclass
class Leader:
    """A redrawn row of leader dots: center of each dot, baseline, radius, color."""

    centers: list[float]
    base: float
    radius: float
    color: tuple[float, float, float]


@dataclass
class Plan:
    erase: list[Cell]
    runs: list[Run]
    leaders: list[Leader]
    clear: list[tuple[float, float, float, float]] = field(default_factory=list)  # old vector dot leaders to erase
    moves: list[tuple[Cell, float, float]] = field(default_factory=list)  # scan: page numbers whose ink is pasted at a new (x, baseline)


def wrap(text: str, caps: list[float], width) -> list[str] | None:
    """Distribute words over lines with the per-line width limits `caps`; None if they do not fit."""
    lines: list[str] = []
    cur = ""
    for w in text.split():
        trial = f"{cur} {w}".strip()
        if cur and width(trial) > caps[len(lines)]:
            lines.append(cur)
            if len(lines) >= len(caps):
                return None
            cur = w
        else:
            cur = trial
        if width(cur) > caps[len(lines)]:
            return None
    lines.append(cur)
    return lines


def plan_entry(entry: Entry, text: str, toc: TocPage, fonts: Fonts, raster: bool = False) -> Plan | None:
    first, page = entry.lines[0], entry.page
    if not fonts.supports(first, text):
        return None
    limit = entry.limit or toc.right_limit
    font, page_font = fonts.get(first), fonts.get(page)
    page_w = page_font.text_length(page.text.strip(), fontsize=page.size)  # pyright: ignore[reportArgumentType] - pymupdf annotates fontsize as int; it takes any number
    for factor in SHRINK_STEPS:
        size = first.size * factor

        def width(t: str, size=size) -> float:
            return font.text_length(t, fontsize=size)  # pyright: ignore[reportArgumentType] - pymupdf annotates fontsize as int; it takes any number

        gap = max(toc.gap, MIN_GAP * size)
        if entry.aligned:
            caps = [page.x0 - MIN_GAP * size - c.x0 for c in entry.lines]
        else:
            caps = [limit - c.x0 for c in entry.lines]
        lines = wrap(text, caps, width)
        if lines is None:
            continue
        last = len(lines) - 1
        end = entry.lines[last].x0 + width(lines[last])
        page_x = page.x0 if entry.aligned else end + gap
        if (
            page_x + page_w > max(limit, page.x1 + 0.15 * size) + 0.5
        ):  # Noto draws digits slightly wider than the source font: right-aligned page numbers may overflow by up to 0.15 em
            continue
        runs = [Run(t, entry.lines[i].x0, entry.lines[i].base, size, first) for i, t in enumerate(lines)]
        erase = list(entry.lines)
        if raster:  # OCR boxes are often shorter than the ink: extend the title's last line up to the page number
            erase[-1] = replace(erase[-1], x1=max(erase[-1].x1, page.x0 - 0.5 * first.size))
        page_base = entry.lines[last].base
        moves = []
        if abs(page_x - page.x0) > 0.3 or abs(page_base - page.base) > 0.3:
            erase.append(page)
            if raster:  # scan: paste the page number's ink strokes, do not retype it from OCR (OCR often misreads digits)
                moves.append((page, page_x, page_base))
            else:
                runs.append(Run(page.text.strip(), page_x, page_base, page.size, page))
        leaders = []
        if entry.leader:
            if not entry.leader.vector:
                erase.append(entry.leader)
            leaders.append(plan_leader(entry.leader, end + 0.5 * size, page_x - 0.5 * size, page_base))
        return Plan(erase, runs, leaders, [entry.leader.rect] if entry.leader and entry.leader.vector else [], moves)
    return None


def plan_leader(old: Cell, start: float, stop: float, base: float) -> Leader:
    """Leader dots between `start` and `stop`, with the same pitch and grid as the original dots so rows stay aligned in columns."""
    if old.vector:
        pitch, radius = old.pitch, old.radius
        origin = old.x0 + radius
    else:
        n = max(1, dot_count(old.text))
        dot = 0.25 * old.size
        pitch = max((old.x1 - old.x0 - dot) / (n - 1), 1.2 * dot) if n > 1 else 2 * dot
        origin = old.x0 + dot / 2
        radius = 0.07 * old.size
    k = max(0, math.ceil((start - origin) / pitch))
    centers = []
    while origin + k * pitch <= stop:
        centers.append(origin + k * pitch)
        k += 1
    return Leader(centers, base, radius, old.color)


def plan_heading(heading: Heading, text: str, toc: TocPage, fonts: Fonts) -> Plan | None:
    cell = heading.line
    if not fonts.supports(cell, text):
        return None
    font = fonts.get(cell)
    limit = heading.limit or toc.right_limit
    right_anchored = cell.x1 > limit - 6  # right-aligned text (text at the end of odd pages): keep the right edge, grow to the left
    left_bound = min(cell.x0, toc.width - limit) - 0.5
    for factor in SHRINK_STEPS:
        size = cell.size * factor
        width = font.text_length(text, fontsize=size)  # pyright: ignore[reportArgumentType] - pymupdf annotates fontsize as int; it takes any number
        if right_anchored and cell.x1 - width >= left_bound:
            return Plan([cell], [Run(text, cell.x1 - width, cell.base, size, cell)], [])
        if not right_anchored and cell.x0 + width <= limit:
            return Plan([cell], [Run(text, cell.x0, cell.base, size, cell)], [])
    return None


def redraw(page, toc: TocPage, raster: bool = False) -> list[str]:
    """Redraw one page (copied from the source page). Return the keys that did not fit, which stay in English.
    `raster`: scanned page; the source text is pixels, so it is painted over with the background instead of being redacted."""
    fonts = Fonts()
    plans: list[Plan] = []
    skipped: list[str] = []
    if raster:
        scan.measure(page, toc, fonts)  # font size, italics, ink color measured from the image (the OCR layer does not know them)
    for key, _ in toc.keyed():
        text = toc.texts.get(key)
        if not text:
            skipped.append(key)
            continue
        if key[0] == "h":
            plan = plan_heading(toc.headings[int(key[1:])], text, toc, fonts)
        else:
            plan = plan_entry(toc.entries[int(key[1:])], text, toc, fonts, raster)
        if plan is None:
            skipped.append(key)
        else:
            plans.append(plan)
    if raster:
        scan.paint(page, toc.frame, [cell for plan in plans for cell in plan.erase], [m for plan in plans for m in plan.moves])
    else:
        for plan in plans:
            for cell in plan.erase:
                x0, y0, x1, y1 = cell.rect
                page.add_redact_annot(pymupdf.Rect(x0 - 0.3, y0 + 0.5, x1 + 0.3, y1 - 0.5), fill=False)
        page.apply_redactions(images=pymupdf.PDF_REDACT_IMAGE_NONE, graphics=pymupdf.PDF_REDACT_LINE_ART_NONE)  # pyright: ignore[reportAttributeAccessIssue] - pymupdf re-exports its C constants at runtime
    clears = [r for plan in plans for r in plan.clear]
    for x0, y0, x1, y1 in clears:  # vector dot leaders: only erase drawings fully inside this box, leave backgrounds and larger rules alone
        page.add_redact_annot(pymupdf.Rect(x0 - 0.8, y0 - 0.8, x1 + 0.8, y1 + 0.8), fill=False)
    if clears and not raster:
        page.apply_redactions(images=pymupdf.PDF_REDACT_IMAGE_NONE, graphics=pymupdf.PDF_REDACT_LINE_ART_REMOVE_IF_COVERED)  # pyright: ignore[reportAttributeAccessIssue] - pymupdf re-exports its C constants at runtime
    registered: set[str] = set()
    for plan in plans:
        for run in plan.runs:
            name = fonts.name(run.cell)
            if name not in registered:
                fonts.register(page, run.cell)
                registered.add(name)
            point = pymupdf.Point(*toc.frame.to_page(run.x, run.base))
            mat = pymupdf.Matrix(1, 0, SLANT, 1, 0, 0) if run.cell.italic else pymupdf.Matrix(1, 0, 0, 1, 0, 0)
            if toc.frame.angle:  # tilted scanned page: text is rotated with the page
                mat = mat * pymupdf.Matrix(ROTATE_SIGN * math.degrees(toc.frame.angle))
            morph = (point, mat) if (run.cell.italic or toc.frame.angle) else None
            page.insert_text(point, run.text, fontname=name, fontsize=run.size, color=run.cell.color, morph=morph)
        for leader in plan.leaders:
            shape = page.new_shape()
            for cx in leader.centers:
                shape.draw_circle(pymupdf.Point(*toc.frame.to_page(cx, leader.base - leader.radius)), leader.radius)
            shape.finish(color=None, fill=leader.color, width=0)
            shape.commit()
    return skipped


def build_pages(src: pymupdf.Document, tocs: list[TocPage], raster: bool = False) -> pymupdf.Document:
    """Temporary document: the redrawn contents pages, in the order of `tocs`. `raster`: `src` is a scanned PDF (the source text
    lives in the image)."""
    work = pymupdf.open()
    for toc in tocs:
        work.insert_pdf(src, from_page=toc.index, to_page=toc.index)
    for j, toc in enumerate(tocs):
        if raster:  # `src` is the OCRed PDF: drop the invisible OCR text layer (English), keep images and drawings
            work[j].add_redact_annot(work[j].rect, fill=False)  # pyright: ignore[reportArgumentType] - pymupdf takes fill=False for no fill
            work[j].apply_redactions(images=pymupdf.PDF_REDACT_IMAGE_NONE, graphics=pymupdf.PDF_REDACT_LINE_ART_NONE)  # pyright: ignore[reportAttributeAccessIssue] - pymupdf re-exports its C constants at runtime
        toc.links = clean_links(src[toc.index])
        for key in redraw(work[j], toc, raster):
            log.warning(
                "trang %d: mục %s không vẽ lại được (không vừa chỗ hoặc có ký tự font Noto không có), giữ bản BabelDOC", toc.index + 1, key
            )
    try:
        work.subset_fonts()
    except Exception as e:  # noqa: BLE001 - fonttools missing or an unusual font: accept a larger file
        log.warning("không thu gọn được font của trang mục lục: %s", e)
    return work


def _save(doc: pymupdf.Document, path: Path) -> None:
    tmp = path.with_name(path.name + ".tmp")
    doc.save(str(tmp), garbage=1, deflate=True)
    doc.close()
    os.replace(tmp, path)


def apply_to_mono(path: Path, work: pymupdf.Document, tocs: list[TocPage]) -> None:
    doc = pymupdf.open(str(path))
    for j, toc in enumerate(tocs):
        transplant(doc, work, j, toc.index)
        replace_links(doc[toc.index], doc[toc.index].rect, toc.links)
    _save(doc, path)
