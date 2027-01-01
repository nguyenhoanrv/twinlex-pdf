"""Where does a box of the layout model come to differ? layout.py SOURCE.pdf PROBE_OUT MODEL.onnx

Takes what `engine-probe layout` saved and repeats each step alone with the libraries of the Python core: rendering with PyMuPDF,
scaling with OpenCV, then the same input through ONNX Runtime on the CPU and on Core ML."""

import json
import sys
import tempfile
import time
from pathlib import Path

import cv2
import numpy as np
import onnxruntime
import pymupdf

SIDE = 1024


def fitted(image):
    h, w = image.shape[:2]
    r = min(SIDE / h, SIDE / w)
    rh, rw = int(round(h * r)), int(round(w * r))
    small = cv2.resize(image, (rw, rh), interpolation=cv2.INTER_LINEAR)
    top, left = (SIDE - rh) // 2, (SIDE - rw) // 2
    return cv2.copyMakeBorder(small, top, SIDE - rh - top, left, SIDE - rw - left, cv2.BORDER_CONSTANT, value=(114, 114, 114))


def compare(name, a, b):
    """Boxes of two runs: how many found a partner, and the largest differences among the partners."""
    a, b = ([r for r in rows if r[4] > 0.25] for rows in (a, b))
    left, worst, score = list(b), 0.0, 0.0
    alone = []
    for row in a:
        best = min((o for o in left if o[5] == row[5]), key=lambda o: max(abs(x - y) for x, y in zip(o[:4], row[:4])), default=None)
        gap = max(abs(x - y) for x, y in zip(best[:4], row[:4])) if best else 1e9
        if gap > 20:
            alone.append(row)
            continue
        left.remove(best)
        worst, score = max(worst, gap), max(score, abs(best[4] - row[4]))
    return len(a), len(b), alone + left, worst, score


def main(source, out, model):
    report = json.loads((out / "layout.json").read_text())
    doc = pymupdf.open(source)
    options = onnxruntime.SessionOptions()
    for name, size in (("batch", 1), ("height", SIDE), ("width", SIDE)):
        options.add_free_dimension_override_by_name(name, size)
    sessions = {"cpu": onnxruntime.InferenceSession(model, providers=["CPUExecutionProvider"])}
    if sys.platform == "darwin":
        sessions["coreml"] = onnxruntime.InferenceSession(
            model, options, providers=[("CoreMLExecutionProvider", {"ModelCacheDirectory": tempfile.mkdtemp()}), "CPUExecutionProvider"]
        )
    answers = {name: [] for name in sessions}
    pixels = changed = farthest = 0
    scaling = unequal = 0
    for number, page in enumerate(report["pages"]):
        shape = (page["height"], page["width"], 3)
        rust = np.fromfile(out / f"{number}.rgb", np.uint8).reshape(shape)
        pixmap = doc[number].get_pixmap(dpi=72)
        python = np.frombuffer(pixmap.samples, np.uint8).reshape(pixmap.height, pixmap.width, 3)
        gap = np.abs(python.astype(int) - rust.astype(int)).max(axis=2)
        pixels, changed, farthest = pixels + gap.size, changed + int((gap > 0).sum()), max(farthest, int(gap.max()))
        scaled = np.fromfile(out / f"{number}.input", np.uint8).reshape(3, SIDE, SIDE)
        off = np.abs(fitted(rust[:, :, ::-1]).transpose(2, 0, 1).astype(int) - scaled)
        scaling, unequal = max(scaling, int(off.max())), unequal + int((off > 0).sum())
        for name, session in sessions.items():
            began = time.perf_counter()
            rows = session.run(None, {"images": scaled[None].astype(np.float32) / 255})[0][0]
            own = fitted(python[:, :, ::-1]).transpose(2, 0, 1)[None].astype(np.float32) / 255
            answers[name].append((rows.tolist(), (time.perf_counter() - began) * 1e3, session.run(None, {"images": own})[0][0].tolist()))
    print(f"rendering: {changed} of {pixels} pixels differ from PyMuPDF {pymupdf.__version__}, by at most {farthest}")
    print(f"scaling: differs from OpenCV by at most {scaling}, in {unequal} of {len(report["pages"]) * 3 * SIDE * SIDE} values")
    times = [page["model_ms"] for page in report["pages"]]
    print(f"Rust {report['provider']}: {np.median(times):.0f} ms a page, loading {report['load_ms']:.0f} ms")
    for name, pages in answers.items():
        print(f"Python {name}: {np.median([ms for _, ms, _ in pages]):.0f} ms a page")
    sides = {"rust": [page["rows"] for page in report["pages"]]}
    for name, pages in answers.items():
        sides[f"python {name}"] = [rows for rows, _, _ in pages]
        sides[f"python {name}, own rendering"] = [own for _, _, own in pages]
    names = list(sides)
    for i, a in enumerate(names):
        for b in names[i + 1 :]:
            results = [compare(a, x, y) for x, y in zip(sides[a], sides[b])]
            alone = [row for r in results for row in r[2]]
            scores = ", ".join(f"{row[4]:.3f}" for row in alone[:12])
            print(
                f"{a} / {b}: {sum(r[0] for r in results)} / {sum(r[1] for r in results)} boxes, {len(alone)} alone ({scores}),"
                f" partners within {max(r[3] for r in results):.3f} px and {max(r[4] for r in results):.4f} score"
            )


main(sys.argv[1], Path(sys.argv[2]), sys.argv[3])
