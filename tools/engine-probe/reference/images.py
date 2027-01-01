"""Runs Twinlex's image code on the fixtures and saves what it read and every OpenCV call it made: images.py OUT SOURCE.pdf...

Files with `scan` in their name are only read, as the scan path does. At most three pages of each. A drawn figure is added.

OUT/<name>-<page>.png + lines.json: the page images and the lines RapidOCR read (as `rapid_engine.raw_lines` returns them).
OUT/calls.json + calls/*.bin: arguments and results of the OpenCV calls, which `engine-probe image-ops` repeats.
OUT/<name>-<page>-erased.png: the picture after the text was removed."""

import json
import os
import resource
import sys
import time
from pathlib import Path

os.environ["TWINLEX_IMAGE_OCR"] = "rapid"
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "packages" / "core" / "src"))

import cv2  # noqa: E402
import numpy as np  # noqa: E402
import pymupdf  # noqa: E402

from twinlex import rapid_engine  # noqa: E402
from twinlex.imagepage import layout, render, rotated, vision  # noqa: E402

OUT, SOURCES = Path(sys.argv[1]), [Path(name) for name in sys.argv[2:]]
MOST = 12  # calls kept for each function
SKIPPED = {"cvtColor", "imencode", "putText", "rectangle", "imwrite"}
calls, counts = [], {}
(OUT / "calls").mkdir(parents=True, exist_ok=True)


def saved(value):
    if isinstance(value, np.ndarray):
        name = f"{len(list((OUT / 'calls').iterdir()))}.bin"
        np.ascontiguousarray(value).tofile(OUT / "calls" / name)
        return {"file": name, "shape": list(value.shape), "type": str(value.dtype)}
    if isinstance(value, (tuple, list)):
        return [saved(v) for v in value]
    return value.item() if isinstance(value, np.generic) else value


class Recorder:
    """Stands in for the module `cv2` inside Twinlex."""

    def __getattr__(self, name):
        real = getattr(cv2, name)
        if not callable(real) or name in SKIPPED:
            return real

        def call(*args, **kwargs):
            counts[name] = counts.get(name, 0) + 1
            keep = counts[name] <= MOST or name in ("inpaint", "HoughLinesP")
            given = [saved(a) for a in args] if keep else None
            began = time.perf_counter()
            result = real(*args, **kwargs)
            if keep:
                # `line`, `floodFill` and the polygons draw into an argument
                drawn = {"floodFill": 1, "line": 0, "fillPoly": 0, "fillConvexPoly": 0}.get(name)
                answer = saved(args[drawn] if drawn is not None else result)
                ms = (time.perf_counter() - began) * 1e3
                calls.append({"name": name, "args": given, "options": {k: saved(v) for k, v in kwargs.items()}, "result": answer, "ms": ms})
            return result

        return call


for module in (layout, render, rotated, vision):
    module.cv2 = Recorder()


def figure() -> Path:
    """A drawing with a label along a diagonal arrow, over a gradient: the case that needs HoughLinesP and inpainting."""
    h, w = 900, 1400
    ramp = np.linspace(0, 1, w)[None, :, None] * np.array([40, 70, 20]) + np.linspace(0, 1, h)[:, None, None] * np.array([30, 10, 60])
    image = (np.array([150, 170, 150]) + ramp).astype(np.uint8)
    pad = np.zeros((h, w), np.uint8)
    cv2.putText(pad, "Feedback signal", (470, 440), cv2.FONT_HERSHEY_DUPLEX, 1.6, 255, 3, cv2.LINE_AA)
    cv2.line(pad, (380, 475), (1010, 475), 255, 3, cv2.LINE_AA)
    pad = cv2.warpAffine(pad, cv2.getRotationMatrix2D((700, 450), 25, 1), (w, h), flags=cv2.INTER_CUBIC)
    cv2.putText(pad, "Control loop of the router", (80, 120), cv2.FONT_HERSHEY_DUPLEX, 1.5, 255, 3, cv2.LINE_AA)
    cv2.putText(pad, "Output stage", (900, 800), cv2.FONT_HERSHEY_DUPLEX, 1.4, 255, 3, cv2.LINE_AA)
    image = (image * (1 - pad[..., None] / 255.0) + np.array([35, 25, 20]) * (pad[..., None] / 255.0)).astype(np.uint8)
    doc = pymupdf.open()
    page = doc.new_page(width=w / 2, height=h / 2)
    page.insert_image(page.rect, stream=cv2.imencode(".png", image)[1].tobytes())
    doc.save(OUT / "figure.pdf")
    return OUT / "figure.pdf"


def main():
    lines, times = {}, {}
    for source in [*SOURCES, figure()]:
        doc = pymupdf.open(source)
        fonts = render.Fonts()
        scanned = "scan" in source.stem
        for index in range(min(3, len(doc))):
            name = f"{source.stem}-{index}"
            image = vision.page_image(source, index).image
            cv2.imwrite(str(OUT / f"{name}.png"), image)
            engine = rapid_engine.get_engine(unclip_ratio=None if scanned else 1.8, threads=1 if scanned else None)
            began = time.perf_counter()
            raw = rapid_engine.raw_lines(image, engine)
            times[name] = round(time.perf_counter() - began, 3)
            polygons = engine(image, return_word_box=True).boxes
            lines[name] = {
                "all_boxes": [np.asarray(p).tolist() for p in polygons],
                "lines": [{"text": t, "score": s, "box": list(b)[:4], "words": [[w, list(wb)] for w, wb in ws]} for t, s, b, ws, _ in raw],
            }
            if scanned:
                continue
            scan = vision.read_page(source, index)
            blocks, labels, texts = rotated.split(scan)
            outputs = {b.id: "Bản dịch thử" for b in texts if b.translate}
            page = doc[index]
            erased = rotated.erase(scan, labels, outputs, page)
            picture, _ = render.erase(erased, blocks, set(outputs))
            cv2.imwrite(str(OUT / f"{name}-erased.png"), picture)
            rotated.render(scan, blocks, labels, outputs, page, fonts)
        doc.save(OUT / f"{source.stem}-redrawn.pdf")
    (OUT / "lines.json").write_text(json.dumps(lines, ensure_ascii=False, indent=1))
    (OUT / "calls.json").write_text(json.dumps(calls))
    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / (1e6 if sys.platform == "darwin" else 1e3)
    print(json.dumps({"read_s": times, "calls": counts, "peak_rss_mb": round(peak)}))


main()
