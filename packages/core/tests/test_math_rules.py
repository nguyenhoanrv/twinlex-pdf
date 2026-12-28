"""Test that fraction bars and root overlines stay with their formula.

  uv run pytest -q packages/core/tests/test_math_rules.py

The unit tests need nothing; the pipeline one needs samples/ and runs BabelDOC.
"""

import os
import subprocess
import sys
import uuid

import pikepdf
import pymupdf
import pytest

from support.paths import CORE
from twinlex.math_rules import fill_rules

SHORT = b"q 1 0 0 1 100 100 cm [] 0 d 0 J 0.398 w 0 0 m 20 0 l S Q"
NOT_RULES = (
    b"q [] 0 d 0 J 0.398 w 0 0 m 200 0 l S Q",  # the frame of a table
    b"q [3] 0 d 0 J 0.398 w 0 0 m 20 0 l S Q",  # dashed
    b"q [] 0 d 0 J 0.398 w 0 0 m 0 20 l S Q",  # vertical
    b"q /CS0 CS 1 SC [] 0 d 0 J 0.398 w 0 0 m 20 0 l S Q",  # a color the fill cannot be told from
)


def pdf_with(path, font: str, *pages: bytes):
    doc = pikepdf.new()
    for content in pages:
        doc.add_blank_page(page_size=(300, 300))
        page = doc.pages[-1]
        fonts = pikepdf.Dictionary(F1=pikepdf.Dictionary(Type=pikepdf.Name.Font, BaseFont=pikepdf.Name(f"/{font}")))
        page.obj["/Resources"] = pikepdf.Dictionary(Font=fonts)
        page.obj["/Contents"] = doc.make_stream(content)
    doc.save(path)
    return path


def drawings(path, page: int = 0) -> list:
    with pymupdf.open(path) as doc:
        return doc[page].get_drawings()


def test_a_short_rule_becomes_a_filled_rectangle_that_looks_the_same(check, tmp_path):
    source = pdf_with(tmp_path / "a.pdf", "ABCDEF+CMSY10", b"1 0 0 RG " + SHORT, SHORT)
    out = tmp_path / "out.pdf"
    check(fill_rules(source, [0], out) == 1, "chỉ đổi vạch của trang được dịch")
    (rule,) = drawings(out)
    check(rule["type"] == "f" and rule["fill"] == (1.0, 0.0, 0.0), f"tô đặc, giữ màu của nét ({rule['type']} {rule['fill']})")
    rect = rule["rect"]
    check(abs(rect.width - 20) < 0.01 and abs(rect.height - 0.398) < 0.01, f"cùng chiều dài và độ dày ({rect})")
    check(abs((rect.y0 + rect.y1) / 2 - 200) < 0.01, f"cùng vị trí ({rect})")
    check(drawings(out, 1)[0]["type"] == "s", "trang không dịch giữ nguyên")


def test_other_lines_and_documents_without_tex_math_are_left_alone(check, tmp_path):
    out = tmp_path / "out.pdf"
    check(fill_rules(pdf_with(tmp_path / "a.pdf", "CMSY10", *NOT_RULES), None, out) == 0, "không phải vạch công thức thì không đổi")
    check(fill_rules(pdf_with(tmp_path / "b.pdf", "Helvetica", SHORT), None, out) == 0, "tài liệu không dùng font toán TeX")
    check(not out.exists(), "không có gì để đổi thì không ghi file")


def rules_near(path, page: int, x: float, y: float) -> list:
    """The thin horizontal drawings of `page` (1-based) within a line of (x, y)."""
    return [
        d["rect"] for d in drawings(path, page - 1) if d["rect"].height < 1 and abs(d["rect"].x0 - x) < 20 and abs(d["rect"].y0 - y) < 8
    ]


def translate(pdf, pages: str, out, url: str):
    cmd = [sys.executable, "-m", "twinlex.cli", "translate", str(pdf), "--out", str(out), "--no-review", "--ignore-cache"]
    cmd += ["--no-figure-labels", "--pages", pages, "--model", f"openai/stub-{uuid.uuid4().hex[:8]}", "--api-base", url]
    cmd += ["--env-file", os.devnull]
    proc = subprocess.run(cmd, capture_output=True, text=True, env={**os.environ, "OPENAI_API_KEY": "stub"}, cwd=CORE, timeout=900)
    assert proc.returncode == 0, proc.stderr[-500:]
    return out / f"{pdf.stem}.vi.mono.pdf"


@pytest.mark.slow
@pytest.mark.samples
def test_rules_in_a_real_run(check, sample, stub_llm, tmp_path):
    url = stub_llm().url
    # The overline of the square root that ends a sentence on page 5 starts at x=480; the translated sentence ends further left
    attention = translate(sample("attention/attention-is-all-you-need.pdf"), "5", tmp_path / "attention", url)
    lines = rules_near(attention, 5, 468, 709)
    check(len(lines) == 1 and lines[0].x0 < 474, f"vạch căn đi theo công thức ({lines})")
    # The fraction of page 6 is one BabelDOC only partly takes as a formula: its bar must not be deleted
    bert = translate(sample("bert/bert.pdf"), "6", tmp_path / "bert", url)
    check(len(rules_near(bert, 6, 488, 408)) == 1, "vạch phân số không bị mất")
