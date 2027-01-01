"""Bring back the turned text BabelDOC leaves out.

BabelDOC keeps level text and text read from bottom to top, and drops every other character without a word: a note in the right margin
read from top to bottom, a slanted watermark, text upside down. They come back from the source page, untranslated like the text read
from bottom to top: the content of that page is copied without its level text, paths and pictures, as one form drawn over the translated
page. A page is left alone when it is rotated, or when it still has turned text (a page BabelDOC did not touch).
"""

import math
import os
from collections.abc import Iterator
from dataclasses import dataclass, field, replace
from pathlib import Path

import pikepdf
import pymupdf

KEPT_BY_BABELDOC = (0.0, 90.0)  # degrees
TOLERANCE = 0.1
FORM = "/TwinlexTurned"
MAX_DEPTH = 5  # forms inside forms

_SHOW = {"Tj", "TJ", "'", '"'}
_PATH = {"m", "l", "c", "v", "y", "h", "re"}
_PAINT = {"S", "s", "f", "F", "f*", "B", "B*", "b", "b*", "n"}
_UNUSED = {"Tf", "sh", "INLINE IMAGE", "MP", "DP", "d0", "d1", "BX", "EX"}
_NAMED = {"gs": "/ExtGState", "cs": "/ColorSpace", "CS": "/ColorSpace", "scn": "/Pattern", "SCN": "/Pattern"}
_INVISIBLE = (3, 7)  # text rendering modes

Matrix = pikepdf.Matrix


def is_dropped(degrees: float) -> bool:
    """Whether BabelDOC leaves out text turned by `degrees`, counted against the clock."""
    return not any(abs(math.remainder(degrees - kept, 360)) <= TOLERANCE for kept in KEPT_BY_BABELDOC)


def _has_dropped(page: pymupdf.Page) -> bool:
    return any(is_dropped(-math.degrees(math.atan2(s["dir"][1], s["dir"][0]))) for s in page.get_texttrace() if s["type"] != 3)


@dataclass
class _State:
    ctm: Matrix
    font: list | None = None
    mode: int = 0


@dataclass
class _Copy:
    """What is kept of one content stream: its operators and the resources they name."""

    parts: list[bytes] = field(default_factory=list)
    names: dict[str, set[str]] = field(default_factory=dict)
    forms: dict[str, pikepdf.Object] = field(default_factory=dict)
    draws: bool = False

    def add(self, operands, operator: str) -> None:
        self.parts.append(pikepdf.unparse_content_stream([(operands, pikepdf.Operator(operator))]))


class _Filter:
    def __init__(self, doc: pikepdf.Pdf):
        self.doc = doc
        config = doc.Root.get("/OCProperties", {}).get("/D", {})
        self.hidden = {layer.objgen for layer in config.get("/OFF", [])}  # pyright: ignore[reportGeneralTypeIssues] - a pikepdf array is iterable

    def _is_hidden(self, layer: pikepdf.Object | None) -> bool:
        if not isinstance(layer, pikepdf.Dictionary):
            return False
        groups = layer.get("/OCGs", layer)
        return any(g.objgen in self.hidden for g in (groups if isinstance(groups, pikepdf.Array) else [groups]))  # pyright: ignore[reportGeneralTypeIssues]

    def copy(self, content, resources: pikepdf.Object, ctm: Matrix, depth: int = 0) -> _Copy:  # noqa: PLR0912, PLR0915 - one branch per kind of operator
        """`content` with its dropped text only."""
        out = _Copy()
        state, saved = _State(ctm), []
        text = line = Matrix()
        leading = 0.0
        path: list[tuple[list, str]] = []
        layers: list[bool] = []  # marked content around this place: whether it is a hidden layer
        for instruction in pikepdf.parse_content_stream(content):
            operands, op = list(instruction.operands), str(instruction.operator)
            if op in _PATH or op in ("W", "W*"):
                path.append((operands, op))
            elif op in _PAINT:
                if any(name in ("W", "W*") for _, name in path):  # a path that clips
                    for part in path:
                        out.add(*part)
                    out.add([], "n")
                path = []
            elif op == "q":
                saved.append((replace(state), len(out.parts), out.draws))
                out.draws = False
                out.add([], "q")
            elif op == "Q":
                if saved:
                    state, start, drew = saved.pop()
                    if out.draws:
                        out.add([], "Q")
                    else:
                        del out.parts[start:]  # nothing was drawn in there
                    out.draws |= drew
            elif op == "cm":
                state.ctm = Matrix(*map(float, operands)) @ state.ctm
                out.add(operands, op)
            elif op in ("BDC", "BMC"):
                layer = operands[1] if len(operands) > 1 and operands[0] == "/OC" else None
                if isinstance(layer, pikepdf.Name):
                    layer = resources.get("/Properties", {}).get(str(layer))
                layers.append(self._is_hidden(layer))
            elif op == "EMC":
                layers = layers[:-1]
            elif op == "Do":
                self._form(str(operands[0]), resources, state.ctm, depth, out) if not any(layers) else None
            elif op in _SHOW:
                if op in ("'", '"'):
                    line = text = Matrix(1, 0, 0, 1, 0, -leading) @ line
                turned = text @ state.ctm
                if (
                    state.font
                    and state.mode not in _INVISIBLE
                    and not any(layers)
                    and is_dropped(math.degrees(math.atan2(turned.b, turned.a)))
                ):
                    out.add(state.font, "Tf")
                    out.names.setdefault("/Font", set()).add(str(state.font[0]))
                    out.add(operands, op)
                    out.draws = True
                elif op in ("'", '"'):
                    out.add([], "T*")
            elif op == "Tf":
                state.font = operands
            elif op not in _UNUSED:
                if op == "Tr":
                    state.mode = int(operands[0])
                elif op == "BT":
                    text = line = Matrix()
                elif op == "Tm":
                    text = line = Matrix(*map(float, operands))
                elif op in ("Td", "TD"):
                    x, y = map(float, operands)
                    leading = -y if op == "TD" else leading
                    text = line = Matrix(1, 0, 0, 1, x, y) @ line
                elif op == "TL":
                    leading = float(operands[0])
                elif op == "T*":
                    text = line = Matrix(1, 0, 0, 1, 0, -leading) @ line
                if op in _NAMED and operands and isinstance(operands[-1], pikepdf.Name):
                    out.names.setdefault(_NAMED[op], set()).add(str(operands[-1]))
                out.add(operands, op)
        return out

    def _form(self, name: str, resources: pikepdf.Object, ctm: Matrix, depth: int, out: _Copy) -> None:
        form = resources.get("/XObject", {}).get(name)
        if (
            not isinstance(form, pikepdf.Stream)
            or form.get("/Subtype") != "/Form"
            or depth >= MAX_DEPTH
            or self._is_hidden(form.get("/OC"))
        ):
            return
        matrix = Matrix(*map(float, form.get("/Matrix", [1, 0, 0, 1, 0, 0])))  # pyright: ignore[reportArgumentType]
        inside = form.get("/Resources", resources)
        copy = self.copy(form, inside, matrix @ ctm, depth + 1)
        if copy.draws:
            out.forms[name] = self.form(copy, inside, form["/BBox"], matrix)
            out.add([pikepdf.Name(name)], "Do")
            out.draws = True

    def form(self, copy: _Copy, resources: pikepdf.Object, box: pikepdf.Object, matrix: Matrix) -> pikepdf.Object:
        kept = pikepdf.Dictionary()
        for kind, names in copy.names.items():
            known = resources.get(kind, {})
            kept[kind] = pikepdf.Dictionary({name: known[name] for name in sorted(names) if name in known})
        if copy.forms:
            kept["/XObject"] = pikepdf.Dictionary(copy.forms)
        made = self.doc.make_stream(b"\n".join(copy.parts))
        made["/Type"], made["/Subtype"] = pikepdf.Name.XObject, pikepdf.Name.Form
        made["/BBox"], made["/Matrix"], made["/Resources"] = box, pikepdf.Array(matrix.shorthand), kept
        return made


def _pages(source: Path, output: Path) -> Iterator[int]:
    """Indexes of the pages whose turned text is gone."""
    with pymupdf.open(str(source)) as src, pymupdf.open(str(output)) as out:
        if len(src) != len(out):  # only some pages were kept: which is which is unknown
            return
        for before, after in zip(src.pages(), out.pages()):
            if before.rotation or after.rotation or before.mediabox != after.mediabox:
                continue
            if _has_dropped(before) and not _has_dropped(after):
                yield int(before.number or 0)


def restore_turned_text(source: Path, output: Path) -> int:
    """Draws the turned text of `source` over the pages of `output` that lost it, in place; returns how many pages changed. On an error the
    file is untouched."""
    wanted = list(_pages(source, output))
    if not wanted:
        return 0
    changed = 0
    tmp = output.with_name(output.name + ".turned")
    try:
        with pikepdf.open(str(source)) as src, pikepdf.open(str(output)) as out:
            kept = _Filter(src)
            for index in wanted:
                page, target = src.pages[index], out.pages[index]
                copy = kept.copy(page, page.resources, Matrix())
                if not copy.draws:
                    continue
                form = kept.form(copy, page.resources, page.mediabox, Matrix())
                name = target.add_resource(out.copy_foreign(src.make_indirect(form)), pikepdf.Name.XObject, pikepdf.Name(FORM))
                target.contents_add(b"q", prepend=True)
                target.contents_add(b"Q q " + str(name).encode() + b" Do Q")
                changed += 1
            if changed:
                out.save(str(tmp), compress_streams=True)
        if changed:
            os.replace(tmp, output)
    finally:
        tmp.unlink(missing_ok=True)
    return changed
