"""RapidOCR engine (PP-OCRv6 small, ONNX) shared by the scanned-PDF path (`ocr_rapid.py`, the OCRmyPDF plugin) and the image-page
path (`imagepage/rapid.py`, replacing Apple Vision where it is not available): model folder, first-download lock, warm-up read,
text line reading.

The model (about 31 MB) downloads itself on first use into ~/.cache/twinlex/rapidocr. The core bundled in the app ships the
model and points to it with the TWINLEX_RAPIDOCR_MODELS variable: that folder is only read, no network needed.
"""

from __future__ import annotations

import contextlib
import os
import sys
import threading
from pathlib import Path

from filelock import FileLock  # inter-process lock on both macOS and Windows

CACHE_DIR = Path("~/.cache/twinlex/rapidocr").expanduser()
BUNDLED_ENV = "TWINLEX_RAPIDOCR_MODELS"
MIN_MODEL_FILES = 2  # detection model and recognition model

_LOCAL = threading.local()
_BUILD_LOCK = threading.Lock()


def bundled_dir() -> Path | None:
    """The bundled model folder if the environment variable points to a place with enough onnx files; otherwise None (use the
    cache, download when needed)."""
    value = os.environ.get(BUNDLED_ENV)
    if value and len(list(Path(value).glob("*.onnx"))) >= MIN_MODEL_FILES:
        return Path(value)
    return None


def model_dir() -> Path:
    return bundled_dir() or CACHE_DIR


@contextlib.contextmanager
def _download_lock():
    """Lock between threads and OCRmyPDF worker processes: two parties downloading the model for the first time at once overwrite
    each other and leave a broken onnx file. The bundled model (read-only) needs no lock."""
    if bundled_dir():
        with _BUILD_LOCK:
            yield
        return
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    with _BUILD_LOCK, FileLock(CACHE_DIR / ".lock"):
        yield


def get_engine(det_only: bool = False, unclip_ratio: float | None = None, threads: int | None = 1):
    """One engine per calling thread, separate for text reading and for detection only (get_deskew).

    RapidOCR remembers the use_det/use_rec flags of the previous call, so one engine is never shared between threads or between
    the two jobs. `threads`: ONNX thread count; 1 for the scan path because OCRmyPDF already runs pages in parallel, None to let
    ONNX choose (the image-page path reads one page at a time). `unclip_ratio`: how much detection boxes are expanded; None keeps
    the model default (dense document pages), the image-page path uses 1.8 because wider boxes read slides more accurately.
    """
    key = (det_only, unclip_ratio, threads)
    cache = getattr(_LOCAL, "engines", None)
    if cache is None:
        cache = _LOCAL.engines = {}
    if key not in cache:
        from rapidocr import RapidOCR

        root = model_dir()
        params = {
            "Global.log_level": "error",
            "Global.use_cls": False,
            "Global.use_rec": not det_only,
            "Global.model_root_dir": str(root),
            "Rec.rec_batch_num": 1,
        }  # the default of 6 lines per batch pads lines to the widest one: 2-3 times slower, same text
        if threads is not None:
            params["EngineConfig.onnxruntime.intra_op_num_threads"] = threads
        if unclip_ratio is not None:
            params["Det.unclip_ratio"] = unclip_ratio
        with _download_lock():
            if not any(root.glob("*.onnx")):
                print(f"Lần đầu OCR: đang tải model RapidOCR (khoảng 31 MB) vào {root}", file=sys.stderr, flush=True)
            try:
                engine = RapidOCR(params=params)
            except Exception as exc:
                if any(root.glob("*.onnx")):
                    raise
                raise RuntimeError(f"không tải được model OCR RapidOCR vào {root} (lần OCR đầu tiên cần mạng): {exc}") from exc
            if not det_only:
                _warm_up(engine)
        cache[key] = engine
    return cache[key]


def _warm_up(engine) -> None:
    """RapidOCR only downloads and loads the recognition model on the first read that contains text; run that read inside the
    download lock so other threads never see a half-written model file."""
    import cv2
    import numpy as np

    image = np.full((64, 256, 3), 255, dtype=np.uint8)
    cv2.putText(image, "OCR 2024", (8, 44), cv2.FONT_HERSHEY_SIMPLEX, 1.2, (0, 0, 0), 2)
    engine(image)


Box = tuple[float, float, float, float]


def raw_lines(image, engine, lang: str = "en") -> list[tuple[str, float, Box, list[tuple[str, Box]], bool]]:
    """(text, confidence, line box, [(word, word box)], word boxes came from the model) in pixels of the BGR image, in the order
    the engine returns them.

    `lang` "en" (default) drops lines with Han, kana or Hangul (`cjk.FOREIGN_SCRIPT_RE`): the multilingual model sometimes reads
    icons as Han characters, which an English source does not contain. `lang` "ja" keeps them and groups the one-character boxes
    the model returns for lines with kanji into "words" by script (`group_words`), so the text layer does not come out as "A P I".
    Without model word boxes, the line box is split by character count (the last flag is False)."""
    import numpy as np

    from .cjk import FOREIGN_SCRIPT_RE as cjk
    from .tilted_box import with_quad

    r = engine(image, return_word_box=True)
    if r.boxes is None:
        return []

    def box(poly):
        p = np.asarray(poly, dtype=float).reshape(-1, 2)
        return float(p[:, 0].min()), float(p[:, 1].min()), float(p[:, 0].max()), float(p[:, 1].max())

    out = []
    for i, (poly, text, score) in enumerate(zip(r.boxes, r.txts, r.scores)):
        if not text.strip() or (lang != "ja" and cjk.search(text)):
            continue
        words, native = [], False
        if r.word_results and i < len(r.word_results) and r.word_results[i]:
            words = [(t, box(b)) for t, _, b in r.word_results[i] if t.strip()]
            native = bool(words)
        if not words:
            x0, y0, x1, y1 = box(poly)
            span = (x1 - x0) / max(1, len(text))
            pos = 0
            for w in script_runs(text) if lang == "ja" else text.split():
                start = text.index(w, pos)
                words.append((w, (x0 + start * span, y0, x0 + (start + len(w)) * span, y1)))
                pos = start + len(w)
        elif lang == "ja":
            words = group_words(text, words)
        out.append((text, float(score), with_quad(box(poly), np.asarray(poly).reshape(-1, 2).tolist()), words, native))
    return out


def script_runs(text: str) -> list[str]:
    """A contiguous CJK run is one word, a non-CJK run (Latin, digits) between two spaces is one word."""
    import regex

    from .cjk import CLASS

    return regex.findall(rf"[{CLASS}]+|[^\s{CLASS}]+", text)


def group_words(text: str, words: list[tuple[str, Box]]) -> list[tuple[str, Box]]:
    """Group the "words" RapidOCR returns for a line with Japanese text (one box per character) into words by script: a
    contiguous CJK run is one word, a contiguous Latin or digit run (no space between them in the line text) is one word; the word
    box is the union of the character boxes. Two Latin words separated by a real space stay two words. "APIの設計" gives "API" and
    "の設計"."""
    from .cjk import has_cjk

    out: list[tuple[str, Box, bool]] = []
    pos = 0
    for t, b in words:
        start = text.find(t, pos)
        spaced = start > pos and any(c.isspace() for c in text[pos:start])
        if start >= 0:
            pos = start + len(t)
        cjk = has_cjk(t)
        if out and not spaced and out[-1][2] == cjk:
            prev_t, pb, _ = out[-1]
            out[-1] = (prev_t + t, (min(pb[0], b[0]), min(pb[1], b[1]), max(pb[2], b[2]), max(pb[3], b[3])), cjk)
        else:
            out.append((t, b, cjk))
    return [(t, b) for t, b, _ in out]
