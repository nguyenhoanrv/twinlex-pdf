"""Test the image-page redraw route on the 3 sample slides, without calling an LLM.

  uv run pytest -q packages/core/tests/test_imagepage_render.py
  IMAGEPAGE_RENDER_COMPARE=DIR uv run pytest -q packages/core/tests/test_imagepage_render.py
      # writes original | translation side by side for visual review

Uses the translations saved in packages/core/tests/fixtures/slides-opus-effort-vi.json (keyed by page number and source text). Passes when:
  - there is no drawing warning (text does not leave its container, does not overlap other blocks, font size ≥ 70% of the original size);
  - the output has the same page count and page size as the original and is at most 1.5 times the original's file size;
  - `get_text()` of mono contains the translated text;
  - running Vision on the mono image shows no original English text poking through in the translated blocks.
Needs samples/slides/opus-effort-levels.pdf and Apple Vision.
"""

import json
import os
import re
from pathlib import Path

import cv2
import numpy as np
import pymupdf
import pytest

from support.image_ocr import SLIDES, require_vision
from support.paths import TEST_FIXTURES
from twinlex.imagepage.layout import analyze
from twinlex.imagepage.render import normalize, write_pdfs
from twinlex.imagepage.vision import image_only_pages, read_page, recognize

MAX_MONO_RATIO = 1.5


def outputs_for(layout, table: dict[str, str]) -> dict[int, str]:
    outs = {}
    for b in layout.blocks:
        if not b.translate:
            continue
        value = table.get(re.sub(r"</?b>", "", b.marked))
        if value is None:
            # Apple Vision reads differently across macOS versions (an icon becomes "00", "Pass rate" runs together), so a block may be
            # missing from the fixture. That block is still redrawn with the very text that was read: this test checks the rebuilt image,
            # not the translation.
            print(f"  không có bản dịch trong fixture cho {b.text!r}: vẽ lại bằng chữ gốc")
            value = re.sub(r"</?b>", "", b.marked)
        outs[b.id] = value if "<b>" in b.marked else re.sub(r"</?b>", "", value)
    return outs


def render_png(pdf: Path, index: int, dpi: int = 200) -> np.ndarray:
    with pymupdf.open(str(pdf)) as doc:
        pix = doc[index].get_pixmap(dpi=dpi)
        rgb = np.frombuffer(pix.samples, np.uint8).reshape(pix.h, pix.w, pix.n)[:, :, :3]
        return cv2.cvtColor(rgb, cv2.COLOR_RGB2BGR)


@pytest.mark.samples
@pytest.mark.macos
def test_render(check, sample, tmp_path):
    pdf = sample(SLIDES)
    require_vision()
    compare = Path(os.environ["IMAGEPAGE_RENDER_COMPARE"]) if os.environ.get("IMAGEPAGE_RENDER_COMPARE") else None
    table = json.loads((TEST_FIXTURES / "slides-opus-effort-vi.json").read_text(encoding="utf-8"))["pages"]
    inputs = {}
    for i in image_only_pages(pdf):
        scan = read_page(pdf, i)
        layout = analyze(scan)
        inputs[i] = (scan, layout, outputs_for(layout, table[str(i + 1)]))

    mono = tmp_path / "mono.pdf"
    reports = write_pdfs(pdf, inputs, mono)
    with pymupdf.open(str(pdf)) as src, pymupdf.open(str(mono)) as m:
        check(len(m) == len(src), f"số trang: gốc {len(src)}, mono {len(m)}")
        for i in range(len(src)):
            sw, sh = src[i].rect.width, src[i].rect.height
            check(
                abs(m[i].rect.width - sw) <= 0.01 and abs(m[i].rect.height - sh) <= 0.01,
                f"trang {i + 1}: mono {m[i].rect} cùng khổ gốc {src[i].rect}",
            )
        mono_text = [normalize(p.get_text()) for p in m]
    ratio = mono.stat().st_size / pdf.stat().st_size
    print(f"dung lượng: gốc {pdf.stat().st_size / 1e3:.0f} KB, mono {mono.stat().st_size / 1e3:.0f} KB ({ratio:.2f}x)")
    check(ratio <= MAX_MONO_RATIO, f"mono nặng {ratio:.2f} lần bản gốc (≤ 1,5)")

    for i, (scan, layout, outs) in inputs.items():
        report = reports[i]
        print(
            f"trang {i + 1}: vẽ {len(report.drawn)} khối, xóa {report.erased} mảng, cỡ chữ nhỏ nhất "
            f"{min(d.scale for d in report.drawn):.0%}, cảnh báo {len(report.warnings)}"
        )
        check(not report.warnings, f"trang {i + 1}: không có cảnh báo vẽ {report.warnings}")
        for b in layout.blocks:
            if b.id in outs and normalize(outs[b.id]) != normalize(b.text):
                missing = next((word for word in normalize(outs[b.id]).split()[:3] if word not in mono_text[i]), None)
                check(missing is None, f"trang {i + 1}: get_text() của mono có chữ dịch {outs[b.id][:40]!r} (thiếu {missing!r})")
        # the original text must not poke through: Vision reads the mono image, the source text of translated blocks is gone
        seen = normalize(" ".join(t for t, *_ in recognize(render_png(mono, i))))
        for b in layout.blocks:
            if b.id in outs and normalize(outs[b.id]) != normalize(b.text):
                src_text = normalize(b.text)
                check(
                    not (len(src_text) >= 6 and src_text in seen and src_text not in normalize(outs[b.id])),
                    f"trang {i + 1}: chữ gốc không lòi ra: {b.text!r}",
                )
        if compare:
            compare.mkdir(parents=True, exist_ok=True)
            left, right = render_png(pdf, i, 100), render_png(mono, i, 100)
            cv2.imwrite(str(compare / f"trang-{i + 1}.png"), np.hstack([left, right]))
