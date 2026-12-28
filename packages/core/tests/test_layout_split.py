"""Test that a box of the layout model holding a list, or a chapter number over its title, is cut, and prose is not.

uv run pytest -q packages/core/tests/test_layout_split.py
"""

import json
import os
import subprocess
import sys
import uuid

import numpy as np
import pymupdf
import pytest

from support.paths import CORE
from twinlex.layout_split import split_box, split_result

BOX = (50.0, 90.0, 400.0, 300.0)


def words(*lines: str, x: float = 60, size: float = 10, step: float = 16) -> list[tuple]:
    """PyMuPDF words of `lines`; a tab puts what follows in the text column."""
    out = []
    for i, line in enumerate(lines):
        y = 100 + i * step
        head, _, tail = line.rpartition("\t")
        at = x
        if head:
            out.append((at, y, at + len(head) * size / 2, y + size, head))
            at = x + 20
        elif line.startswith("\t"):
            at = x + 20
        for word in tail.split():
            out.append((at, y, at + len(word) * size / 2, y + size, word))
            at += (len(word) + 1) * size / 2
    return out


def texts(parts, found: list[tuple]) -> list[str]:
    return [" ".join(w[4] for w in found if y0 <= (w[1] + w[3]) / 2 < y1) for _, y0, _, y1 in parts]


LIST = words("1\tDesk research for the team", "2\tSecondary research", "\tExtra: guidelines", "3\tAutoethnography")


def test_a_numbered_list_is_cut_by_item(check):
    parts = split_box("plain text", BOX, LIST)
    check(
        texts(parts, LIST) == ["1 Desk research for the team", "2 Secondary research", "Extra: guidelines", "3 Autoethnography"],
        f"mỗi mục một khung, kể cả dòng không số xuống hàng khi còn chỗ ({texts(parts, LIST)})",
    )
    check(all(a[3] == b[1] for a, b in zip(parts, parts[1:])), "các khung nối tiếp nhau, không chồng")


def test_a_wrapped_item_stays_whole(check):
    found = words("1\tDefine the problem and describe the decision to be", "\taddressed here", "2\tDefine them", "3\tEvaluate them")
    check(texts(split_box("plain text", (50, 90, 330, 300), found), found)[0].endswith("to be addressed here"), "dòng nối của mục ở lại")


def test_prose_is_left_whole(check):
    prose = words(
        "The study ran in three waves and in",
        "2019 it reached the second school where",
        "2020 was lost to the pandemic so the last",
    )
    check(split_box("plain text", BOX, prose) == [], "dòng bắt đầu bằng năm không phải danh sách")
    two = words("1\tOne", "2\tTwo", "and some text that follows it")
    check(split_box("plain text", BOX, two) == [], "chưa đủ ba số liên tiếp")
    check(split_box("figure", BOX, LIST) == [], "chỉ cắt khung chữ")


def test_a_chapter_number_is_cut_from_its_title(check):
    found = words("05", "RESEARCH METHODS", size=40, step=60)
    check(texts(split_box("title", (50, 90, 500, 300), found), found) == ["05", "RESEARCH METHODS"], "số chương tách khỏi tiêu đề")
    check(split_box("title", (50, 90, 500, 300), words("Service design", "methods")) == [], "tiêu đề hai dòng giữ nguyên")


class Box:
    def __init__(self, xyxy, conf, cls):
        self.xyxy, self.conf, self.cls = xyxy, conf, cls


def test_a_second_box_over_the_same_list_is_dropped(check):
    doc = pymupdf.open()
    page = doc.new_page()
    for i in range(3):
        page.insert_text((60, 110 + i * 16), f"{i + 1}")
        page.insert_text((80, 110 + i * 16), "Method")
    area = np.array([55, 95, 200, 150], dtype=np.float32)

    class Result:
        names = {0: "abandon", 1: "plain text"}
        boxes = [Box(area.copy(), 0.9, 0), Box(area.copy(), 0.8, 1)]

    result = Result()
    check(split_result(result, page) == 1, "cắt một khung")
    check(len(result.boxes) == 3 and all(b.cls == 1 for b in result.boxes), "khung trùng nhãn khác bị bỏ, không gom lại danh sách")


@pytest.mark.slow
def test_a_list_reaches_the_model_item_by_item(check, stub_llm, tmp_path):
    items = ["Preparatory research for the team", "Secondary research", "Autoethnography", "Online ethnography", "Focus groups"]
    doc = pymupdf.open()
    page = doc.new_page()
    page.insert_text((60, 90), "Research methods of the library", fontsize=20)
    for i, item in enumerate(items):
        page.insert_text((70, 160 + i * 16), str(i + 1), fontsize=10)
        page.insert_text((90, 160 + i * 16), item, fontsize=10)
    doc.save(tmp_path / "list.pdf")
    out = tmp_path / "out"
    cmd = [sys.executable, "-m", "twinlex.cli", "translate", str(tmp_path / "list.pdf"), "--out", str(out), "--no-review"]
    cmd += ["--ignore-cache", "--model", f"openai/stub-{uuid.uuid4().hex[:8]}", "--api-base", stub_llm().url, "--env-file", os.devnull]
    proc = subprocess.run(cmd, capture_output=True, text=True, env={**os.environ, "OPENAI_API_KEY": "stub"}, cwd=CORE, timeout=900)
    check.require(proc.returncode == 0, f"dịch xong (mã {proc.returncode}) {proc.stderr[-500:]}")
    sources = [v["src"] for v in json.loads((out / "translations.json").read_text(encoding="utf-8"))["items"].values()]
    found = [s for s in sources if any(item in s for item in items)]
    check(len(found) == len(items), f"mỗi mục là một đoạn riêng ({found})")
