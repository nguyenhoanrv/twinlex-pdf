"""Line boxes that remember a tilted outline. OCR engines report an upright box around each line; for a diagonal label that box is
far taller than the text, so the four real corners have to travel with it."""

import math
from collections.abc import Sequence

MIN_TILT_DEG = 2.0  # a flatter line is handled as horizontal text
MIN_RISE_SHARE = 0.15  # the slope must add this much of the text height to the upright box: corner jitter on a short word does not
MAX_TILT_DEG = 75.0  # a steeper line is vertical text, handled by the upright-box rules

Point = tuple[float, float]


class TiltedBox(tuple):
    """An (x0, y0, x1, y1) box that also carries `quad`: top-left, top-right, bottom-right, bottom-left of the text itself."""

    quad: tuple[Point, ...]

    def __new__(cls, box: Sequence[float], quad: Sequence[Sequence[float]]):
        self = super().__new__(cls, box)
        self.quad = tuple((float(x), float(y)) for x, y in quad)
        return self


def tilt_degrees(quad: Sequence[Sequence[float]]) -> float:
    """Slope of the top and bottom edges. The image y axis points down, so a positive angle descends to the right."""
    tl, tr, br, bl = quad
    dx = (tr[0] - tl[0]) + (br[0] - bl[0])
    dy = (tr[1] - tl[1]) + (br[1] - bl[1])
    return math.degrees(math.atan2(dy, dx))


def with_quad(box: tuple[float, float, float, float], quad: Sequence[Sequence[float]]) -> tuple[float, float, float, float]:
    """`box` as it is for a horizontal or vertical line, a `TiltedBox` for a diagonal one."""
    if len(quad) != 4:
        return box
    angle = tilt_degrees(quad)
    if not MIN_TILT_DEG <= abs(angle) <= MAX_TILT_DEG:
        return box
    tl, tr, br, bl = quad
    rise = math.dist(tl, tr) * math.sin(math.radians(abs(angle)))
    if rise < MIN_RISE_SHARE * math.dist(tl, bl):
        return box
    return TiltedBox(box, quad)  # pyright: ignore[reportReturnType] - a 4-tuple subclass
