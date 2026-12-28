"""Read the text of image pages with RapidOCR, replacing Apple Vision where it is unavailable (Linux) or when forced with
TWINLEX_IMAGE_OCR=rapid.

`recognize` returns exactly the type of `vision.recognize`, so the layout and redraw stages after it cannot tell the difference.
Configuration from the 2026-11-25 Linux OCR evaluation (passed the per-image-group gate, compared with
Vision):
  - the angle classifier is off (it wrongly flips long thin lines), and lines of Han, kana, Hangul are dropped (in `rapid_engine`);
  - `Det.unclip_ratio` 1.8: a wide detection box reads slides and photos more accurately;
  - the detection box is wider than the text, so the line box is shrunk vertically to the real ink (measured with `layout._ink`,
    robust to image backgrounds and gradients; not shrunk horizontally because faint text close to the background colour does not
    count as ink and a horizontal shrink cuts words off);
  - PP-OCR word boxes fall short at the left edge, so they are widened by 0.16 of the line height on both sides, without
    overlapping the neighbouring word or leaving the line box.
"""

from __future__ import annotations

import numpy as np

from .. import rapid_engine
from ..tilted_box import TiltedBox
from .vision import Word

UNCLIP_RATIO = 1.8
INK_MARGIN = 0.06  # margin left around the ink, relative to the ink height
WORD_PAD = 0.16  # word box widening, relative to the line height

Box = tuple[float, float, float, float]


def recognize(image: np.ndarray, languages: tuple[str, ...] = ("en-US",)) -> list[tuple[str, float, Box, list[Word]]]:
    """Like `vision.recognize`: (text, confidence, line box in px, words). The model is multilingual, so `languages` only selects the
    filter mode: with `ja-*` Japanese text is kept and character boxes are grouped into words, otherwise CJK lines are dropped."""
    from .layout import _ink, _ring

    engine = rapid_engine.get_engine(unclip_ratio=UNCLIP_RATIO, threads=None)
    out = []
    lang = "ja" if any(code.lower().startswith("ja") for code in languages) else "en"
    for text, conf, box, words, native in rapid_engine.raw_lines(image, engine, lang):
        quad = box.quad if isinstance(box, TiltedBox) else None
        ring = _ring(image, box, 4)
        bg = tuple(int(v) for v in np.median(ring, axis=0)[::-1]) if len(ring) else (255, 255, 255)
        ink = _ink(image, box, bg, [Word(t, b) for t, b in words] or None)
        if ink is not None:
            _, (_, iy0, _, iy1), _ = ink
            margin = INK_MARGIN * (iy1 - iy0)
            top, bottom = max(iy0 - margin, box[1]), min(iy1 + margin, box[3])
            box = (box[0], top, box[2], bottom)
            words = [(t, (b[0], max(b[1], top), b[2], min(b[3], bottom))) for t, b in words]
        if native:
            words = _pad_words(box, words)
        if quad:
            box = TiltedBox(box, quad)
        out.append((text, conf, box, [Word(t, b) for t, b in words]))
    return out


def _pad_words(line: Box, words: list[tuple[str, Box]]) -> list[tuple[str, Box]]:
    height = line[3] - line[1]
    padded = []
    for i, (text, b) in enumerate(words):
        left = words[i - 1][1][2] if i else line[0]
        right = words[i + 1][1][0] if i + 1 < len(words) else line[2]
        padded.append(
            (
                text,
                (
                    min(b[0], max(b[0] - WORD_PAD * height, left)),
                    min(b[1], line[1]),
                    max(b[2], min(b[2] + WORD_PAD * height, right)),
                    max(b[3], line[3]),
                ),
            )
        )
    return padded
