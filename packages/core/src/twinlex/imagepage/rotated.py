"""Diagonal text in figures and image pages (a label along a connector arrow, a stamp). Each line is rotated level, measured
by the same layout code as horizontal text, erased along its tilted outline and redrawn at its original angle."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass, replace
from pathlib import Path

import cv2
import numpy as np

from ..tilted_box import MIN_TILT_DEG, TiltedBox, tilt_degrees
from .layout import Block, PageLayout, analyze
from .render import (
    ASCENT,
    DESCENT,
    FONT_NAMES,
    MIN_SCALE,
    SCALE_STEP,
    STRONG_DIST,
    DrawnBlock,
    Fonts,
    PageRender,
    normalize,
    parse_words,
    render_page,
)
from .vision import Line, PageScan, Word


@dataclass
class RotatedLabel:
    block: Block  # measured in the levelled crop; `bbox_pt` is the upright box on the page
    angle: float  # degrees, positive descends to the right
    to_image: np.ndarray  # 2x3, levelled crop -> figure image
    level: np.ndarray  # the levelled crop, connector lines painted out
    lines: np.ndarray  # mask of those connector lines in the figure image: never erased
    flat: bool  # the background around the label is one colour


MAX_SKEW_DEG = 8.0  # a median slope below this is a crooked scan; above it, the lines really are diagonal labels


def split(scan: PageScan, debug_dir: Path | None = None) -> tuple[PageLayout, list[RotatedLabel], list[Block]]:
    """(layout of the lines that run with the page, diagonal labels, every text block to translate). A crooked scan tilts all its
    lines alike: they stay in the layout, and only lines that slope differently from the page are treated as diagonal."""
    angles = [tilt_degrees(ln.bbox_px.quad) if isinstance(ln.bbox_px, TiltedBox) else 0.0 for ln in scan.lines]
    skew = float(np.median(angles)) if angles else 0.0
    skew = skew if abs(skew) < MAX_SKEW_DEG else 0.0
    diagonal = [isinstance(ln.bbox_px, TiltedBox) and abs(a - skew) >= MIN_TILT_DEG for ln, a in zip(scan.lines, angles)]
    layout = analyze(replace(scan, lines=[ln for ln, d in zip(scan.lines, diagonal) if not d]), debug_dir)
    tilted = [ln for ln, d in zip(scan.lines, diagonal) if d]
    labels = [lb for n, ln in enumerate(tilted) if (lb := build(scan, ln, len(layout.blocks) + n))]
    return layout, labels, layout.blocks + [lb.block for lb in labels]


def render(scan: PageScan, layout: PageLayout, labels: list[RotatedLabel], outputs: dict[int, str], page, fonts: Fonts) -> PageRender:
    """Redraws a whole figure or image page: horizontal blocks through `render_page`, diagonal labels at their own angle."""
    erased = erase(scan, labels, outputs, page)
    report = render_page(erased, layout, outputs, page, fonts)
    drawn, warnings = draw(scan, labels, outputs, page, fonts)
    report.drawn += drawn
    report.warnings += warnings
    return report


def _connectors(level: np.ndarray, text_width: float, text_height: float) -> np.ndarray:
    """Mask of the near-level strokes longer than the label itself: the arrow a label runs along. Glyphs cannot be that long."""
    background = np.median(level.reshape(-1, 3), axis=0)
    ink = (np.abs(level.astype(np.int16) - background.astype(np.int16)).max(axis=2) > STRONG_DIST).astype(np.uint8) * 255
    found = cv2.HoughLinesP(ink, 1, np.pi / 360, threshold=int(text_width), minLineLength=int(text_width + text_height), maxLineGap=3)
    mask = np.zeros(ink.shape, np.uint8)
    for x0, y0, x1, y1 in np.reshape(found if found is not None else [], (-1, 4)):
        if abs(y1 - y0) <= 0.1 * abs(x1 - x0):
            cv2.line(mask, (int(x0), int(y0)), (int(x1), int(y1)), 255, 5)
    return mask


def build(scan: PageScan, line: Line, block_id: int) -> RotatedLabel | None:
    """Measures the tilted line `line`; None when nothing translatable is found in it."""
    quad = np.array(line.bbox_px.quad, dtype=np.float64)  # type: ignore[attr-defined]
    angle = tilt_degrees(quad.tolist())
    cx, cy = quad.mean(axis=0)
    w = (np.linalg.norm(quad[1] - quad[0]) + np.linalg.norm(quad[2] - quad[3])) / 2
    h = (np.linalg.norm(quad[3] - quad[0]) + np.linalg.norm(quad[2] - quad[1])) / 2
    width, height = int(w * 2 + 4 * h), int(5 * h)
    matrix = cv2.getRotationMatrix2D((float(cx), float(cy)), float(angle), 1.0)
    matrix[0, 2] += width / 2 - cx
    matrix[1, 2] += height / 2 - cy
    level = cv2.warpAffine(scan.image, matrix, (width, height), flags=cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)
    connectors = _connectors(level, w, h)
    level[connectors > 0] = np.median(level.reshape(-1, 3), axis=0).astype(np.uint8)
    box = ((width - w) / 2, (height - h) / 2, (width + w) / 2, (height + h) / 2)
    level_scan = PageScan(scan.index, level, scan.page_w, scan.page_h, (0.0, 0.0), scan.pt_per_px)
    level_scan.lines = [Line(line.text, line.conf, box, level_scan.to_pt(box), [Word(line.text, box)])]
    layout = analyze(level_scan)
    block = next((b for b in layout.blocks if b.translate and b.ink_boxes), None)
    if block is None:
        return None
    block.id = block_id
    block.bbox_pt = scan.to_pt(line.bbox_px)
    flat = any(c.id == block.container and c.flat for c in layout.containers)
    to_image = cv2.invertAffineTransform(matrix)
    lines = cv2.warpAffine(connectors, to_image, (scan.image.shape[1], scan.image.shape[0]), flags=cv2.INTER_NEAREST)
    return RotatedLabel(block, angle, to_image, level, lines, flat)


def _edited(labels: list[RotatedLabel], outputs: dict[int, str]) -> list[RotatedLabel]:
    return [
        lb
        for lb in labels
        if lb.block.translate and outputs.get(lb.block.id) and normalize(outputs[lb.block.id]) != normalize(lb.block.text)
    ]


def _points(matrix: np.ndarray, pts: Sequence[tuple[float, float]]) -> np.ndarray:
    return cv2.transform(np.array([pts], dtype=np.float64), matrix)[0]


def _pad(block: Block) -> int:
    return max(3, int(round(0.1 * block.style.size_px)))


def erase(scan: PageScan, labels: list[RotatedLabel], outputs: dict[int, str], page) -> PageScan:
    """Paints over the translated labels along their tilted outline, patches those areas into `page` and returns the scan with the
    erased image, so that later patches of horizontal text do not bring the original labels back."""
    import pymupdf

    image = scan.image.copy()
    height, width = image.shape[:2]
    boxes = []
    for label in _edited(labels, outputs):
        pad = _pad(label.block)
        mask = np.zeros((height, width), np.uint8)
        for x0, y0, x1, y1 in label.block.ink_boxes:
            corners = [(x0 - pad, y0 - pad), (x1 + pad, y0 - pad), (x1 + pad, y1 + pad), (x0 - pad, y1 + pad)]
            cv2.fillConvexPoly(mask, np.round(_points(label.to_image, corners)).astype(np.int32), 255)
        mask[label.lines > 0] = 0
        if label.flat:
            image[mask > 0] = label.block.style.bg[::-1]
        else:
            image = cv2.inpaint(image, mask, 3, cv2.INPAINT_TELEA)
        x, y, w, h = cv2.boundingRect(mask)
        boxes.append((x, y, x + w, y + h))
    for x0, y0, x1, y1 in boxes:  # cut after every label is erased, so overlapping patches agree
        ok, png = cv2.imencode(".png", image[y0:y1, x0:x1], [cv2.IMWRITE_PNG_COMPRESSION, 9])
        if ok:
            rect = pymupdf.Rect(*scan.to_pt((x0, y0, x1, y1)))
            page.insert_image(rect, stream=png.tobytes(), keep_proportion=False, overlay=True)
    return replace(scan, image=image)


def _free_width(label: RotatedLabel, size: float) -> float:
    """Widest text, centred on the original, that reaches no drawing along the label's own direction."""
    b = label.block
    x0, _, x1, _ = b.ink_boxes[0]
    centre = (x0 + x1) / 2
    top, bottom = max(0, int(b.baseline_px - ASCENT * size)), int(b.baseline_px + DESCENT * size) + 1
    bg = np.array(b.style.bg[::-1], np.int16)
    busy = (np.abs(label.level[top:bottom].astype(np.int16) - bg).max(axis=2) > STRONG_DIST).any(axis=0)
    pad = _pad(b)
    left = np.flatnonzero(busy[: max(0, x0 - pad)])
    right = np.flatnonzero(busy[x1 + pad :])
    lo = left[-1] + 1 if len(left) else 0
    hi = x1 + pad + right[0] if len(right) else label.level.shape[1]
    return max(x1 - x0, 2 * min(centre - lo, hi - centre) - 2 * pad)


def draw(scan: PageScan, labels: list[RotatedLabel], outputs: dict[int, str], page, fonts: Fonts) -> tuple[list[DrawnBlock], list[dict]]:
    """Writes each translation on one line at the label's angle, shrunk down to `MIN_SCALE` to fit; returns (drawn, warnings)."""
    import pymupdf

    drawn: list[DrawnBlock] = []
    warnings: list[dict] = []
    sx, sy = scan.pt_per_px
    ox, oy = scan.origin
    for label in _edited(labels, outputs):
        b = label.block
        key = (b.style.font, b.style.bold)
        text = " ".join(word for word, _ in parse_words(outputs[b.id], b.style.bold))
        if not text:
            continue
        size0 = b.style.size_px
        room = _free_width(label, size0)
        scale = max(MIN_SCALE, min(1.0, room / max(1.0, fonts.width(text, key, size0))))
        scale = max(MIN_SCALE, 1.0 - SCALE_STEP * np.ceil((1.0 - scale) / SCALE_STEP - 1e-9))
        size = size0 * float(scale)
        line_w = fonts.width(text, key, size)
        if line_w > room + 1:
            warnings.append({"page": scan.index + 1, "block": b.id, "type": "overflow", "text": text[:60]})
        x0, _, x1, _ = b.ink_boxes[0]
        px, py = _points(label.to_image, [((x0 + x1) / 2 - line_w / 2, b.baseline_px)])[0]
        start = pymupdf.Point(ox + px * sx, oy + py * sy)
        fonts.install(page, [key])
        page.insert_text(
            start,
            text,
            fontsize=size * sy,
            fontname=FONT_NAMES[key],
            color=tuple(c / 255 for c in b.style.fg),
            morph=(start, pymupdf.Matrix(-label.angle)),
        )
        drawn.append(DrawnBlock(b.id, b.bbox_px, size, float(scale), 1, text))
    return drawn, warnings
