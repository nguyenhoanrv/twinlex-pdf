"""Compares two finished PDFs page by page: compare_pdf.py PYTHON.pdf RUST.pdf [IMAGE_DIR PAGE...]"""

import sys
from pathlib import Path

import numpy as np
import pymupdf


def pixels(page, dpi=100):
    pixmap = page.get_pixmap(dpi=dpi)
    return np.frombuffer(pixmap.samples, np.uint8).reshape(pixmap.height, pixmap.width, 3).astype(int)


def characters(page):
    return [
        (c["c"], *c["origin"], span["size"], span["font"].split("+")[-1])
        for block in page.get_text("rawdict")["blocks"]
        for line in block.get("lines", [])
        for span in line["spans"]
        for c in span["chars"]
    ]


def main(python, rust, folder=None, *shown):
    a, b = pymupdf.open(python), pymupdf.open(rust)
    print(f"size {Path(python).stat().st_size} / {Path(rust).stat().st_size} bytes, pages {len(a)} / {len(b)}")
    same_text = same_places = same_image = total = 0
    worst = (0.0, 0, 0)
    for number in range(len(a)):
        x, y = characters(a[number]), characters(b[number])
        total += len(x)
        same_text += [c[0] for c in x] == [c[0] for c in y]
        close = len(x) == len(y) and all(
            p[0] == q[0] and p[4] == q[4] and max(abs(p[i] - q[i]) for i in (1, 2, 3)) < 0.01 for p, q in zip(x, y)
        )
        same_places += close
        gap = np.abs(pixels(a[number]) - pixels(b[number])).max(axis=2)
        same_image += not gap.any()
        worst = max(worst, (float((gap > 32).mean()), number, int(gap.max())))
        if not close or gap.any():
            print(f"  page {number}: {len(x)} / {len(y)} characters, {(gap > 32).mean():.4%} of the pixels differ clearly, at most {gap.max()}")
    print(f"{len(a)} pages, {total} characters: same text {same_text}, same glyph places {same_places}, same image {same_image}; worst {worst}")
    for number in map(int, shown):
        left, right = pixels(a[number]), pixels(b[number])
        gap = 255 - np.abs(left - right).max(axis=2, keepdims=True).repeat(3, axis=2)
        joined = np.concatenate([left, right, gap], axis=1).astype(np.uint8)
        image = pymupdf.Pixmap(pymupdf.csRGB, joined.shape[1], joined.shape[0], joined.tobytes(), False)
        Path(folder).mkdir(parents=True, exist_ok=True)
        image.save(f"{folder}/page-{number}.png")


main(*sys.argv[1:])
