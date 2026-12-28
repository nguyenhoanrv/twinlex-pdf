"""Keeps fraction bars and root overlines with their formula.

TeX draws them as horizontal strokes, which have no height. BabelDOC 0.7.1 moves the glyphs of a formula with the translated sentence but
leaves such a stroke where it was, striking through whatever text is there now. The same rule drawn as a thin filled rectangle moves
with the formula, and looks the same.

Only the copy of the PDF that BabelDOC reads is changed, on the pages being translated that use TeX math fonts.

The technique follows `server/utils/math_rules.py` of https://github.com/guaguastandup/zotero-pdf2zh (AGPL-3.0).
"""

import re
from pathlib import Path

import pikepdf

MATH_FONT_RE = re.compile(r"(?:^/?|\+)CM(?:MI|SY|EX)\d+", re.I)
# Longer strokes are mostly frames of tables and algorithms, which must not be moved along with a formula next to them
MAX_LENGTH = 72
RULE_OPS = ["d", "J", "w", "m", "l", "S"]  # how TeX draws one rule
STROKE_TO_FILL = {"G": "g", "RG": "rg", "K": "k"}


def _uses_math_font(page: pikepdf.Page) -> bool:
    fonts = page.obj.get("/Resources", {}).get("/Font", {})
    return any(MATH_FONT_RE.search(str(font.get("/BaseFont", ""))) for font in fonts.values())


def _rule(window: list) -> list[float] | None:
    """The rectangle covering the stroke of the instructions `RULE_OPS`, None when they are not a short horizontal rule."""
    (dash, cap, width, start, end, _) = [instruction.operands for instruction in window]
    height = float(width[0])
    length = abs(float(end[0]) - float(start[0]))
    if len(dash[0]) or int(cap[0]) != 0 or height <= 0 or float(start[1]) != float(end[1]):
        return None
    if not 4 * height < length <= MAX_LENGTH:
        return None
    return [min(float(start[0]), float(end[0])), float(start[1]) - height / 2, length, height]


def _rewrite(instructions: list) -> tuple[list, int]:
    """(the instructions with every short rule filled instead of stroked, how many)."""
    out: list = []
    count = 0
    color: tuple[str, list] | None = ("g", [0])  # fill equivalent of the stroke color; None when it cannot be told
    stack: list = []
    ops = [str(instruction.operator) for instruction in instructions]
    for i, instruction in enumerate(instructions):
        op = ops[i]
        if op == "q":
            stack.append(color)
        elif op == "Q":
            color = stack.pop() if stack else None
        elif op in STROKE_TO_FILL:
            color = STROKE_TO_FILL[op], list(instruction.operands)
        elif op in ("CS", "SC", "SCN", "gs"):  # other color spaces, or transparency that may differ between stroke and fill
            color = None
        out.append(instruction)
        if op != "S" or color is None or ops[max(0, i - 5) : i + 1] != RULE_OPS:
            continue
        rect = _rule(instructions[i - 5 : i + 1])
        if rect is None:
            continue
        del out[-3:]  # m, l, S
        fill, operands = color
        for name, args in (("q", []), (fill, operands), ("re", rect), ("f", []), ("Q", [])):
            out.append(pikepdf.ContentStreamInstruction(args, pikepdf.Operator(name)))
        count += 1
    return out, count


def fill_rules(source: Path, pages: list[int] | None, out: Path) -> int:
    """Writes `out` = `source` with the short rules of `pages` (0-based, None: all) filled, and returns their number. Writes nothing when
    there are none. `out` may be `source` itself."""
    total = 0
    with pikepdf.open(str(source), allow_overwriting_input=source == out) as doc:
        for index, page in enumerate(doc.pages):
            if (pages is not None and index not in pages) or not _uses_math_font(page):
                continue
            instructions, count = _rewrite(list(pikepdf.parse_content_stream(page)))
            if count:
                page.obj["/Contents"] = doc.make_stream(pikepdf.unparse_content_stream(instructions))
                total += count
        if total:
            doc.save(str(out))
    return total
