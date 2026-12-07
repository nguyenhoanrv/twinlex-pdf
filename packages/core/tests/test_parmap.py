"""Test the paragraph map (`parmap.py`), the translation memory (`memory.py`) and the proxy lookup (`review.ProxyState`).

  uv run pytest -q packages/core/tests/test_parmap.py                  # the whole suite
  uv run pytest -q packages/core/tests/test_parmap.py -m "not slow"    # skip the real pipeline runs

Parts 1 to 4 run with self-built IL and a fake LLM, no network needed: box normalization, matching translation entries to IL paragraphs
(repeated text, paragraphs spanning columns, CropBox offset from the origin), old or restructured IL files, the translation memory (atomic
write, broken file), lookup by override, memory, sub-batches, proxy tokens. Part 5 runs the real pipeline on the first 2 pages of the test
books (synthetic, and BERT when samples/ is present) through the LLM stub: the map has every paragraph, each paragraph lies inside its page,
the source text matches the PDF's text inside the box, the map pass does not call the LLM, no temporary directory remains, the output has
no `*.debug.*` file or debug text.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid
from pathlib import Path

import pytest

from support import toc
from support.paths import CORE, FIXTURES
from twinlex import memory, parmap
from twinlex.memory import TranslationMemory, source_key
from twinlex.review import BATCH_MARKER, SINGLE_MARKER, Proxy, ProxyState, _with_batch_items, sources_of_batch, split_batch


def raises(fn, exc) -> bool:
    try:
        fn()
    except exc:
        return True
    except Exception:  # noqa: BLE001
        return False
    return False


# ---------- self-built IL ----------
def box(x0, y0, x1, y1):
    return {"x": x0, "y": y0, "x2": x1, "y2": y1}


def write_il(d: Path, pages: list[dict], tracking: dict, typeset: bool = True) -> None:
    """pages: [{"crop": box, "paragraphs": [(debug_id, unicode, box, typeset_box)]}]"""
    il = {
        "page": [
            {
                "cropbox": {"box": p["crop"]},
                "pdf_paragraph": [{"debug_id": did, "unicode": uni, "box": b} for did, uni, b, _ in p["paragraphs"]],
            }
            for p in pages
        ]
    }
    (d / "il_translated.json").write_text(json.dumps(il), encoding="utf-8")
    (d / "translate_tracking.json").write_text(json.dumps(tracking), encoding="utf-8")
    if typeset:
        ts = {
            "page": [
                {
                    "cropbox": {"box": p["crop"]},
                    "pdf_paragraph": [{"debug_id": did, "unicode": uni, "box": tb} for did, uni, _, tb in p["paragraphs"]],
                }
                for p in pages
            ]
        }
        (d / "typsetting.json").write_text(json.dumps(ts), encoding="utf-8")


def item(inp, out, plain, placeholders=None):
    return {"input": inp, "output": out, "pdf_unicode": plain, "placeholders": placeholders or []}


CROP = box(0, 0, 600, 800)


def test_helpers(check):
    check(parmap.normalize_box(box(60, 700, 300, 780), CROP) == [0.1, 0.025, 0.5, 0.125], "khung PDF gốc dưới trái -> 0..1 gốc trên trái")
    check(
        parmap.normalize_box(box(110, 110, 210, 210), box(100, 100, 300, 500)) == [0.05, 0.725, 0.55, 0.975], "CropBox lệch gốc được trừ đi"
    )
    check(parmap.normalize_box(box(-20, -5, 700, 900), CROP) == [0.0, 0.0, 1.0, 1.0], "khung tràn ra ngoài trang bị cắt về 0..1")
    check(parmap.normalize_box([60, 700, 300, 780], CROP) == [0.1, 0.025, 0.5, 0.125], "khung dạng danh sách cũng được")
    check(raises(lambda: parmap.normalize_box(box(0, 0, 1, 1), box(5, 5, 5, 9)), parmap.ILError), "CropBox rỗng báo lỗi")
    ph = [
        {"type": "formula", "id": 1, "placeholder": "{v1}", "formula_chars": "•"},
        {"type": "rich_text", "id": 2, "left_placeholder": "<style id='2'>"},
    ]
    check(
        parmap.clean_translation("{v1}<style id='2'>Xin  chào</style> thế giới", ph) == "•Xin chào thế giới",
        "bỏ thẻ style, thay {vN} bằng ký tự công thức, gộp khoảng trắng",
    )
    check(parmap.clean_translation("{v9}x", ph) == "x", "placeholder không rõ thì bỏ đi, không để lại {v9}")
    a, b = parmap.paragraph_id(3, 1, "Table 1"), parmap.paragraph_id(3, 2, "Table 1")
    check(a != b and a.startswith("p3-01-") and b.startswith("p3-02-"), "chữ lặp trên một trang vẫn có mã khác nhau nhờ thứ tự")
    check(parmap.paragraph_id(3, 1, "Table 1") == a, "mã đoạn ổn định giữa các lần gọi")
    check(
        source_key(" abc \n") == source_key("abc") and source_key("abc") != source_key("abd") and len(source_key("x")) == 16,
        "source_key bỏ khoảng trắng hai đầu, dài 16 ký tự",
    )


def test_il(check, tmp_path):
    tmp = tmp_path
    d = tmp / "il1"
    d.mkdir()
    pages = [
        {
            "crop": CROP,
            "paragraphs": [
                ("A1", "[VI] Xin chào", box(60, 700, 300, 780), box(60, 705, 300, 780)),
                ("A2", "[VI] Bảng 1", box(60, 600, 300, 650), box(60, 600, 300, 650)),
                ("A3", "[VI] Bảng 1", box(60, 500, 300, 550), box(60, 500, 300, 550)),  # same translated text, different source
                ("A4", "E", box(60, 400, 70, 410), box(60, 400, 70, 410)),  # untranslated label
                (None, "chữ không có mã", box(0, 0, 1, 1), box(0, 0, 1, 1)),
            ],
        },
        {
            "crop": CROP,
            "paragraphs": [
                ("B1", "[VI] đoạn đầu vắt trang", box(60, 100, 300, 150), box(60, 100, 300, 150)),
                ("B2", "[VI] Xin chào", box(60, 700, 300, 780), box(60, 700, 300, 780)),  # same translation as on page 1, other source
            ],
        },
    ]
    tracking = {
        "page": [
            {
                "paragraph": [
                    item("Hello", "[VI] Xin chào", "Hello"),
                    item("Table 1", "[VI] Bảng 1", "Table 1 (first)"),
                    item("Table 1b", "[VI] Bảng 1", "Table 1 (second)"),
                ]
            },
            {"paragraph": [item("Hello again", "[VI] Xin chào", "Hello again")]},
        ],
        "cross_page": [{"paragraph": []}, {"paragraph": [item("tail of para", "[VI] đoạn đầu vắt trang", "tail of para")]}],
        "cross_column": [],
    }
    write_il(d, pages, tracking)
    recs = parmap.read_il_paragraphs(d, 0.0)
    check(len(recs) == 5, f"5 đoạn đã dịch (không tính nhãn và đoạn không mã), có {len(recs)}")
    by = {r["id"]: r for r in recs}
    check(len(by) == len(recs), "mọi mã đoạn khác nhau")
    first = recs[0]
    check(
        first["page"] == 1 and first["kind"] == "body" and first["src_text"] == "Hello" and first["dst_text"] == "[VI] Xin chào",
        "đoạn đầu: trang, loại, chữ gốc và chữ dịch",
    )
    check(first["source_key"] == source_key("Hello"), "source_key là hash của `input`")
    check(
        first["src_box"] == [0.1, 0.025, 0.5, 0.125] and first["dst_boxes"] == [[0.1, 0.025, 0.5, 0.11875]],
        "khung gốc lấy từ IL, khung dịch lấy từ typsetting",
    )
    tables = [r for r in recs if r["dst_text"] == "[VI] Bảng 1"]
    check(
        [t["src_text"] for t in tables] == ["Table 1 (first)", "Table 1 (second)"],
        "hai đoạn cùng chữ dịch được nối theo thứ tự với hai nguồn khác nhau",
    )
    check(
        [r["src_text"] for r in recs if r["page"] == 2] == ["Hello again", "tail of para"]
        or {r["src_text"] for r in recs if r["page"] == 2} == {"Hello again", "tail of para"},
        "đoạn trang 2 nối đúng với mục cùng trang, kể cả mục khai trong cross_page",
    )
    b2 = next(r for r in recs if r["page"] == 2 and r["dst_text"] == "[VI] Xin chào")
    check(b2["src_text"] == "Hello again", "chữ dịch trùng với trang 1 vẫn lấy mục của trang 2 (ưu tiên cùng trang)")
    check(all(r["id"].startswith(f"p{r['page']}-") for r in recs), "mã đoạn bắt đầu bằng số trang")

    pairs = parmap.tracking_pairs(d, 0.0)
    check(("Hello", "[VI] Xin chào") in pairs and len(pairs) == 5, "tracking_pairs trả (chữ nguồn, bản dịch) của mọi mục kể cả cross_page")
    check(raises(lambda: parmap.tracking_pairs(d, time.time() + 100), parmap.ILError), "tracking_pairs từ chối file cũ")

    # small label: when the paragraph box is thinner than the laid-out text, the translation box is widened to the character boxes
    tiny = tmp / "il-tiny"
    tiny.mkdir()
    pg = [{"crop": CROP, "paragraphs": [("T1", "[VI] Nhãn", box(100, 500, 140, 502), box(100, 500, 140, 502))]}]
    write_il(tiny, pg, {"page": [{"paragraph": [item("Label", "[VI] Nhãn", "Label")]}], "cross_page": [], "cross_column": []})
    ts = json.loads((tiny / "typsetting.json").read_text(encoding="utf-8"))
    ts["page"][0]["pdf_paragraph"][0]["pdf_paragraph_composition"] = [
        {
            "pdf_line": {
                "pdf_character": [
                    {"char_unicode": "N", "box": box(100, 495, 108, 506)},
                    {"char_unicode": "h", "box": box(108, 495, 120, 506)},
                ]
            }
        },
        {"pdf_character": {"char_unicode": "ã", "box": box(120, 495, 128, 506)}},
        {"pdf_same_style_unicode_characters": {"unicode": "n"}},
    ]
    (tiny / "typsetting.json").write_text(json.dumps(ts), encoding="utf-8")
    rec = parmap.read_il_paragraphs(tiny, 0.0)[0]
    check(
        rec["src_box"] == [0.16667, 0.3725, 0.23333, 0.375] and rec["dst_boxes"] == [[0.16667, 0.3675, 0.23333, 0.38125]],
        f"nhãn nhỏ: khung dịch nới theo ký tự đã xếp ({rec['dst_boxes']})",
    )
    check(
        parmap.typeset_box({"box": box(1, 2, 3, 4)}) == box(1, 2, 3, 4)
        and parmap.typeset_box({"box": box(1, 2, 3, 4), "pdf_paragraph_composition": "không phải danh sách"}) == box(1, 2, 3, 4),
        "không có ký tự hoặc composition lạ thì giữ khung đoạn",
    )

    # no typsetting: use the original box for both sides
    d2 = tmp / "il2"
    d2.mkdir()
    write_il(d2, pages, tracking, typeset=False)
    r2 = parmap.read_il_paragraphs(d2, 0.0)
    check(len(r2) == 5 and r2[0]["dst_boxes"] == [r2[0]["src_box"]], "thiếu typsetting.json thì khung dịch bằng khung gốc")

    # IL older than this run
    check(raises(lambda: parmap.read_il_paragraphs(d, time.time() + 100), parmap.ILError), "file IL cũ hơn mốc bắt đầu bị từ chối")
    # missing file
    empty = tmp / "il-empty"
    empty.mkdir()
    check(raises(lambda: parmap.read_il_paragraphs(empty, 0.0), parmap.ILError), "thiếu file IL báo ILError")
    # broken JSON
    bad = tmp / "il-bad"
    shutil.copytree(d, bad)
    (bad / "il_translated.json").write_text("{không phải json", encoding="utf-8")
    check(raises(lambda: parmap.read_il_paragraphs(bad, 0.0), parmap.ILError), "JSON hỏng báo ILError")
    # changed structure
    moved = tmp / "il-moved"
    shutil.copytree(d, moved)
    (moved / "il_translated.json").write_text(json.dumps({"pages": []}), encoding="utf-8")
    check(raises(lambda: parmap.read_il_paragraphs(moved, 0.0), parmap.ILError), "IL đổi cấu trúc báo ILError chứ không ném KeyError")
    # translated text with no tracking entry: the paragraph is dropped, nothing breaks
    only = tmp / "il-none"
    only.mkdir()
    write_il(only, pages, {"page": [{"paragraph": []}], "cross_page": [], "cross_column": []})
    check(parmap.read_il_paragraphs(only, 0.0) == [], "không có mục theo dõi nào thì bản đồ rỗng, không lỗi")
    # CropBox offset from the origin
    off = tmp / "il-off"
    off.mkdir()
    write_il(
        off,
        [{"crop": box(100, 100, 300, 500), "paragraphs": [("Z", "[VI] a", box(110, 110, 210, 210), box(110, 110, 210, 210))]}],
        {"page": [{"paragraph": [item("a", "[VI] a", "a")]}], "cross_page": [], "cross_column": []},
    )
    check(parmap.read_il_paragraphs(off, 0.0)[0]["src_box"] == [0.05, 0.725, 0.55, 0.975], "CropBox lệch gốc được tính đúng")
    # tracking entry with a formula placeholder
    pl = tmp / "il-ph"
    pl.mkdir()
    out = "[VI] {v1}<style id='2'>Giá trị</style> {v2}"
    write_il(
        pl,
        [{"crop": CROP, "paragraphs": [("P", out, box(0, 0, 100, 100), box(0, 0, 100, 100))]}],
        {
            "page": [
                {
                    "paragraph": [
                        item(
                            "{v1}<style id='2'>Value</style> {v2}",
                            out,
                            "• Value ]",
                            [{"type": "formula", "id": 1, "formula_chars": "•"}, {"type": "formula", "id": 2, "formula_chars": "]"}],
                        )
                    ]
                }
            ],
            "cross_page": [],
            "cross_column": [],
        },
    )
    rec = parmap.read_il_paragraphs(pl, 0.0)[0]
    check(
        rec["dst_text"] == "[VI] •Giá trị ]"
        and rec["src_text"] == "• Value ]"
        and rec["source_key"] == source_key("{v1}<style id='2'>Value</style> {v2}"),
        "chữ dịch sạch, chữ gốc đọc được, source_key theo chữ có placeholder",
    )


def test_rows_and_files(check, tmp_path):
    tmp = tmp_path
    rows = [
        {
            "page": 2,
            "box": [60, 120, 300, 140],
            "page_w": 600,
            "page_h": 800,
            "src": "1 Introduction",
            "dst": "1 Giới thiệu",
            "source_key": source_key("Introduction"),
        },
        {
            "page": 2,
            "box": [60, 100, 300, 118],
            "page_w": 600,
            "page_h": 800,
            "src": "Contents",
            "dst": "Mục lục",
            "source_key": source_key("Contents"),
        },
        {"page": 0, "box": [0, 0, 1200, 10], "page_w": 600, "page_h": 800, "src": "x", "dst": "<b>y</b>", "source_key": "k"},
        {"page": 1, "box": [0, 0, 1, 1], "page_w": 0, "page_h": 800, "src": "bad", "dst": "bad", "source_key": "k"},
    ]
    recs = parmap.records_from_rows("toc", rows)
    check(len(recs) == 3, "hàng có kích thước trang bằng 0 bị bỏ")
    check([r["page"] for r in recs] == [1, 3, 3] and recs[1]["src_text"] == "Contents", "sắp theo trang rồi từ trên xuống")
    check(recs[1]["id"].startswith("p3-01-") and recs[2]["id"].startswith("p3-02-"), "thứ tự trong trang đánh số từ 1")
    check(
        recs[0]["src_box"] == [0.0, 0.0, 1.0, 0.0125] and recs[0]["dst_boxes"] == [recs[0]["src_box"]] and recs[0]["dst_text"] == "y",
        "khung tràn bị cắt, hai bên cùng khung, thẻ <b> bị bỏ",
    )
    # page rotated 90 degrees: image-page blocks (display frame) go back to the unrotated frame; contents rows only fix the page size
    import pymupdf

    rot = tmp / "rot.pdf"
    doc = pymupdf.open()
    pg = doc.new_page(width=600, height=800)
    pg.set_rotation(90)
    doc.save(str(rot))
    doc.close()
    with pymupdf.open(str(rot)) as d:
        unrot = d[0].rect * d[0].derotation_matrix
        want = pymupdf.Rect(100, 50, 300, 150) * d[0].derotation_matrix
        want.normalize()
    img_row = {"page": 0, "box": [100, 50, 300, 150], "page_w": 800, "page_h": 600, "src": "x", "dst": "y", "source_key": "k"}
    fixed = parmap.fix_rotation([img_row], "image", rot)[0]
    check(
        (fixed["page_w"], fixed["page_h"]) == (unrot.width, unrot.height) == (600, 800)
        and all(abs(a - b) < 0.01 for a, b in zip(fixed["box"], tuple(want))),
        f"khối trang ảnh trên trang xoay được đổi về khung chưa xoay ({fixed['box']})",
    )
    toc_fixed = parmap.fix_rotation([{**img_row, "box": [10, 20, 30, 40]}], "toc", rot)[0]
    check(
        toc_fixed["box"] == [10, 20, 30, 40] and (toc_fixed["page_w"], toc_fixed["page_h"]) == (600, 800),
        "hàng mục lục giữ khung (đã chưa xoay) và sửa kích thước trang",
    )
    check(parmap.fix_rotation([img_row], "image", FIXTURES / "text.pdf")[0] == img_row, "trang không xoay giữ nguyên")
    check(
        parmap.fix_rotation([], "image", rot) == []
        and parmap.fix_rotation([{**img_row, "page": 99}], "image", rot)[0]["box"] == [100, 50, 300, 150],
        "không có hàng hoặc trang ngoài tài liệu thì giữ nguyên",
    )
    body = [{"page": 3, "id": "p3-01-aaaaaa"}, {"page": 4, "id": "p4-01-bbbbbb"}]
    merged = parmap.merge_records(body, recs, {3})
    check(
        [r["id"] for r in merged if r["page"] == 3] == [recs[1]["id"], recs[2]["id"]] and any(r["page"] == 4 for r in merged),
        "trang mục lục: hàng thay cho đoạn BabelDOC, trang khác giữ nguyên",
    )
    check(parmap.merge_records(body, [], None) == body, "không có trang thay thế thì giữ nguyên")

    path = parmap.write_map(
        tmp,
        "doc.pdf",
        [{"page": 2, "id": "p2-01-a"}, {"page": 1, "id": "p1-02-b"}, {"page": 1, "id": "p1-10-c"}, {"page": 1, "id": "p1-01-d"}],
        time.time(),
    )
    data = json.loads(path.read_text(encoding="utf-8"))
    check(data["version"] == 1 and data["source_pdf"] == "doc.pdf" and "run_started_at" in data, "bản đồ có version, tên PDF và mốc chạy")
    check(
        [r["id"] for r in data["paragraphs"]] == ["p1-01-d", "p1-02-b", "p1-10-c", "p2-01-a"],
        "đoạn sắp theo trang rồi thứ tự số (10 sau 2)",
    )
    check(not list(tmp.glob("paragraphs.json.*")), "không để lại file tạm sau khi ghi")
    check(parmap.read_map(tmp) is not None, "đọc lại được bản đồ vừa ghi")
    path.write_text("{hỏng", encoding="utf-8")
    check(parmap.read_map(tmp) is None, "bản đồ hỏng đọc ra None")
    path.write_text(json.dumps({"version": 99, "paragraphs": []}), encoding="utf-8")
    check(parmap.read_map(tmp) is None, "bản đồ khác phiên bản đọc ra None")
    check(parmap.read_map(tmp / "khong-co") is None, "thư mục không có bản đồ đọc ra None")


def test_memory(check, tmp_path):
    tmp = tmp_path
    path = tmp / "mem" / "translations.json"
    m = TranslationMemory(path)
    check(m.get("k") is None and len(m) == 0, "bộ nhớ mới trống")
    m.put("k1", "Self-Attention layer", "lớp tự chú ý")
    m.put("k2", "Other", "Khác")
    m.save()
    check(path.is_file() and not list(path.parent.glob("*.tmp")), "ghi file và không để lại file tạm")
    m2 = TranslationMemory(path)
    check(m2.load() and m2.get("k1") == "lớp tự chú ý" and len(m2) == 2, "nạp lại đúng nội dung")
    mtime = path.stat().st_mtime_ns
    time.sleep(0.01)
    m2.save()
    check(path.stat().st_mtime_ns == mtime, "không thay đổi thì không ghi lại file")
    m2.put("k2", "Other", "Khác")
    m2.save()
    check(path.stat().st_mtime_ns == mtime, "đặt lại đúng giá trị cũ cũng không ghi lại")
    check(
        m2.drop_matching(["self-attention"]) == 1 and m2.get("k1") is None and m2.get("k2") == "Khác",
        "xóa theo thuật ngữ không phân biệt hoa thường",
    )
    check(m2.drop_matching(["", "  "]) == 0, "thuật ngữ rỗng không xóa gì")
    m2.save()
    check(TranslationMemory(path).load() and len(json.loads(path.read_text(encoding="utf-8"))["items"]) == 1, "việc xóa được ghi xuống")
    m2.clear()
    m2.save()
    check(json.loads(path.read_text(encoding="utf-8"))["items"] == {}, "clear rồi save ghi bộ nhớ rỗng")
    # many threads doing put and save at once: the final file must have every entry (an old snapshot must not overwrite a newer one)
    import threading

    race = TranslationMemory(tmp / "mem" / "race.json")
    race.model = "openai/m"

    def worker(base: int) -> None:
        for i in range(40):
            race.put(f"k{base}-{i}", "src", "out")
            race.save()

    threads = [threading.Thread(target=worker, args=(b,)) for b in range(8)]
    [th.start() for th in threads]
    [th.join() for th in threads]
    race.save()
    on_disk = json.loads((tmp / "mem" / "race.json").read_text(encoding="utf-8"))
    check(
        len(on_disk["items"]) == 320 and on_disk["model"] == "openai/m",
        f"8 luồng put và save đồng thời: đủ 320 mục trên đĩa ({len(on_disk['items'])})",
    )
    chk = TranslationMemory(tmp / "mem" / "race.json")
    check(chk.load(expect_model="openai/m") and chk.model == "openai/m" and len(chk) == 320, "nạp với đúng model")
    check(
        not TranslationMemory(tmp / "mem" / "race.json").load(expect_model="openai/khac"),
        "khác model thì không nạp (bộ nhớ thay cache BabelDOC theo model)",
    )
    check(TranslationMemory(tmp / "mem" / "race.json").load(), "không đòi model thì nạp bất kể model (dựng lại)")
    forced = TranslationMemory(tmp / "mem" / "forced.json")
    forced.save()
    check(not (tmp / "mem" / "forced.json").exists(), "bộ nhớ trống chưa đổi thì save không ghi")
    forced.save(force=True)
    check((tmp / "mem" / "forced.json").is_file(), "save(force=True) ghi dù không đổi")
    bad_dir = TranslationMemory(tmp / "mem" / "race.json" / "khong-ghi-duoc.json")  # the parent is a file, so writing fails
    bad_dir.put("a", "s", "o")
    try:
        bad_dir.save()
        ok = False
    except OSError:
        ok = True
    check(ok and bad_dir._dirty, "ghi hỏng thì báo lỗi và vẫn đánh dấu cần ghi lại")
    path.write_text("{hỏng", encoding="utf-8")
    m3 = TranslationMemory(path)
    check(not m3.load() and len(m3) == 0, "file hỏng nạp ra bộ nhớ trống, không ném lỗi")
    path.write_text(json.dumps({"version": 2, "items": {}}), encoding="utf-8")
    check(not TranslationMemory(path).load(), "khác phiên bản thì bỏ")
    path.write_text(json.dumps({"version": 1, "items": {"a": {"src": "s", "out": "o"}, "b": {"src": 1}, "c": "x"}}), encoding="utf-8")
    m4 = TranslationMemory(path)
    check(m4.load() and len(m4) == 1 and m4.get("a") == "o", "mục sai dạng bị bỏ, mục đúng giữ lại")
    check(
        not TranslationMemory(tmp / "none.json").load() and not TranslationMemory(None).load(),
        "file không có hoặc không có đường dẫn: nạp trả False",
    )
    TranslationMemory(None).save()
    check(True, "save khi không có đường dẫn không lỗi")
    p = tmp / "atomic.txt"
    memory.atomic_write_text(p, "một")
    memory.atomic_write_text(p, "hai")
    check(p.read_text(encoding="utf-8") == "hai" and not list(tmp.glob("atomic.txt.*")), "atomic_write_text ghi đè và không để file tạm")


# ---------- fake LLM and proxy ----------
class FakeLLM:
    def __init__(self, model="fake/model", fail=False, drop_ids=(), garbage=False):
        self.model, self.calls, self.fail, self.drop_ids, self.garbage = model, [], fail, set(drop_ids), garbage

    def complete(self, messages, **_):
        from twinlex.llm import LLMError

        text = "\n\n".join(str(m["content"]) for m in messages)
        self.calls.append(text)
        if self.fail:
            raise LLMError("hỏng")
        usage = {"prompt_tokens": 10, "completion_tokens": 5}
        if self.garbage:
            return "không phải JSON", usage
        if BATCH_MARKER in text:
            return json.dumps(
                [
                    {"id": int(k) if k.isdigit() else k, "output": "VI:" + v}
                    for k, v in sources_of_batch(text).items()
                    if k not in self.drop_ids
                ],
                ensure_ascii=False,
            ), usage
        if SINGLE_MARKER in text:
            return "VI:" + text.split(SINGLE_MARKER, 1)[1].strip(), usage
        return "ok", usage


def batch_req(inputs: dict, extra_tail: str = ""):
    items = [{"id": i, "input": t, "layout_label": "text"} for i, t in inputs.items()]
    return {
        "messages": [
            {"role": "system", "content": "Bạn là biên dịch viên."},
            {
                "role": "user",
                "content": "Luật...\n\n" + BATCH_MARKER + "\n\n" + json.dumps(items, ensure_ascii=False, indent=2) + extra_tail,
            },
        ]
    }


def outputs_of(payload) -> dict:
    return {str(it["id"]): it["output"] for it in json.loads(payload["choices"][0]["message"]["content"])}


def test_proxy_state(check, tmp_path):
    tmp = tmp_path
    llm = FakeLLM()
    st = ProxyState(llm, review=False, memory=TranslationMemory(tmp / "p1.json"))
    code, pl = st.handle(batch_req({0: "alpha", 1: "beta"}))
    check(code == 200 and outputs_of(pl) == {"0": "VI:alpha", "1": "VI:beta"}, "lần đầu: cả lô đi LLM")
    check(st.stats["llm_items"] == 2 and st.stats["memory"] == 0 and len(st.memory) == 2, "đếm 2 mục qua LLM và ghi vào bộ nhớ")
    check(
        json.loads((tmp / "p1.json").read_text(encoding="utf-8"))["items"][source_key("alpha")] == {"src": "alpha", "out": "VI:alpha"},
        "bộ nhớ được ghi xuống đĩa sau request",
    )
    n = len(llm.calls)
    code, pl = st.handle(batch_req({0: "alpha", 1: "beta"}))
    check(
        len(llm.calls) == n + 1 and st.stats["llm_items"] == 4 and st.stats["memory"] == 0,
        "không bật replay thì bộ nhớ không được dùng: vẫn gọi LLM",
    )
    st.replay = True
    before_calls, before_items = len(llm.calls), st.stats["llm_items"]
    code, pl = st.handle(batch_req({0: "alpha", 1: "beta"}))
    check(
        len(llm.calls) == before_calls and st.stats["llm_items"] == before_items and st.stats["memory"] == 2,
        "replay: cả lô trả từ bộ nhớ, không gọi LLM",
    )
    check(pl["usage"]["total_tokens"] == 0 and outputs_of(pl) == {"0": "VI:alpha", "1": "VI:beta"}, "trả từ bộ nhớ có usage bằng 0")
    # sub-batch: one new paragraph between two old ones, ids out of order
    before = len(llm.calls)
    code, pl = st.handle(batch_req({5: "alpha", 6: "gamma", 7: "beta"}))
    check(
        outputs_of(pl) == {"5": "VI:alpha", "6": "VI:gamma", "7": "VI:beta"}
        and [it["id"] for it in json.loads(pl["choices"][0]["message"]["content"])] == [5, 6, 7],
        "lô con: ghép lại đúng id và đúng thứ tự",
    )
    sub = llm.calls[before]
    check(
        len(llm.calls) == before + 1
        and "gamma" in sub
        and "alpha" not in sub.split(BATCH_MARKER)[1]
        and "beta" not in sub.split(BATCH_MARKER)[1],
        "LLM chỉ nhận đoạn còn thiếu",
    )
    check(st.memory.get(source_key("gamma")) == "VI:gamma", "đoạn mới được ghi vào bộ nhớ")
    # an override always wins, even without replay
    st2 = ProxyState(FakeLLM(), review=False, overrides={source_key("alpha"): "SỬA"})
    code, pl = st2.handle(batch_req({0: "alpha", 1: "beta"}))
    check(
        outputs_of(pl) == {"0": "SỬA", "1": "VI:beta"} and st2.stats["override"] == 1 and st2.stats["llm_items"] == 1,
        "ghi đè được áp ở lượt thường (không cần replay) và chỉ phần còn lại đi LLM",
    )
    st2.replay = True
    st2.memory.put(source_key("alpha"), "alpha", "TỪ BỘ NHỚ")
    code, pl = st2.handle(batch_req({0: "alpha"}))
    check(outputs_of(pl) == {"0": "SỬA"}, "ghi đè thắng bộ nhớ")
    # guard: an edit that loses a placeholder or changes a number is rejected by the proxy, that paragraph takes the normal route
    src_ph = "{v1}Value is 3.5 <style id='2'>here</style>"
    st3 = ProxyState(FakeLLM(), review=False, overrides={source_key(src_ph): "Giá trị 3.5 đây"})
    code, pl = st3.handle(batch_req({0: src_ph}))
    check(
        outputs_of(pl) == {"0": "VI:" + src_ph}
        and st3.stats["override"] == 0
        and st3.rejected == {source_key(src_ph): "placeholder hoặc thẻ khác chữ nguồn"},
        "bản sửa mất placeholder bị từ chối và ghi lý do, đoạn đi LLM",
    )
    st4 = ProxyState(FakeLLM(), review=False, overrides={source_key(src_ph): "{v1}Giá trị 3,5 <style id='2'>đây</style>"})
    code, pl = st4.handle(batch_req({0: src_ph}))
    check(
        outputs_of(pl) == {"0": "{v1}Giá trị 3,5 <style id='2'>đây</style>"} and st4.stats["override"] == 1 and not st4.rejected,
        "đổi 3.5 thành 3,5 và giữ placeholder thì được nhận",
    )
    st5 = ProxyState(FakeLLM(), review=False, overrides={source_key(src_ph): "{v1}Giá trị 4 <style id='2'>đây</style>"})
    st5.handle(batch_req({0: src_ph}))
    check(list(st5.rejected.values()) == ["số khác chữ nguồn"], "đổi chữ số bị từ chối")
    # single request
    code, pl = st.handle({"messages": [{"role": "user", "content": f"Luật.\n{SINGLE_MARKER}\n  hello world  "}]})
    check(
        pl["choices"][0]["message"]["content"] == "VI:hello world" and st.memory.get(source_key("hello world")) == "VI:hello world",
        "request đơn: gọi LLM và ghi bộ nhớ theo chữ đã strip",
    )
    n = len(llm.calls)
    code, pl = st.handle({"messages": [{"role": "user", "content": f"Luật.\n{SINGLE_MARKER}\nhello world"}]})
    check(len(llm.calls) == n and pl["choices"][0]["message"]["content"] == "VI:hello world", "replay: request đơn trả từ bộ nhớ")
    st2.replay = False
    code, pl = st2.handle({"messages": [{"role": "user", "content": f"Luật.\n{SINGLE_MARKER}\nalpha"}]})
    check(pl["choices"][0]["message"]["content"] == "SỬA", "request đơn cũng nhận ghi đè")
    # non-translation request (BabelDOC probing the model)
    code, pl = st.handle({"messages": [{"role": "user", "content": "hi"}]})
    check(
        code == 200 and pl["choices"][0]["message"]["content"] == "ok" and len(st.memory) == 4,
        "request không phải dịch đi thẳng và không vào bộ nhớ",
    )
    # provider error
    bad = ProxyState(FakeLLM(fail=True), review=False)
    code, pl = bad.handle(batch_req({0: "x"}))
    check(code == 502 and bad.stats["errors"] == 1 and len(bad.memory) == 0, "lỗi nhà cung cấp trả 502, không ghi bộ nhớ")
    # unreadable draft: return it unchanged, do not write memory, and do not break when the memory already has paragraphs
    g = ProxyState(FakeLLM(garbage=True), review=False, replay=True)
    g.memory.put(source_key("alpha"), "alpha", "VI:alpha")
    code, pl = g.handle(batch_req({0: "alpha", 1: "zeta"}))
    check(
        code == 200 and pl["choices"][0]["message"]["content"] == "không phải JSON" and g.memory.get(source_key("zeta")) is None,
        "nháp hỏng: trả nguyên nháp, không ghi bộ nhớ",
    )
    # a batch with memory hits where the LLM omits one id: do not merge (avoids empty paragraphs), BabelDOC retries paragraph by paragraph
    gap = ProxyState(FakeLLM(drop_ids={"6"}), review=False, replay=True)
    gap.memory.put(source_key("alpha"), "alpha", "VI:alpha")
    code, pl = gap.handle(batch_req({5: "alpha", 6: "gamma", 7: "delta"}))
    got = outputs_of(pl)
    check(
        code == 200 and "6" not in got and all(v for v in got.values()) and "5" not in got,
        f"LLM bỏ sót id thì không có đoạn rỗng trong câu trả lời ({got})",
    )
    check(
        gap.memory.get(source_key("delta")) == "VI:delta" and gap.memory.get(source_key("gamma")) is None,
        "mục LLM trả về vẫn được ghi nhớ, mục bị bỏ sót thì không",
    )
    # the LLM omits one id
    d = ProxyState(FakeLLM(drop_ids={"1"}), review=False)
    code, pl = d.handle(batch_req({0: "p", 1: "q"}))
    check(d.memory.get(source_key("p")) == "VI:p" and d.memory.get(source_key("q")) is None, "id bị LLM bỏ sót không vào bộ nhớ")
    # entry without `input`, string id, unreadable array
    s = ProxyState(FakeLLM(), review=False, replay=True)
    code, pl = s.handle(batch_req({"a": "one", "b": "two"}))
    check(outputs_of(pl) == {"a": "VI:one", "b": "VI:two"}, "id dạng chuỗi giữ nguyên")
    broken = {"messages": [{"role": "user", "content": BATCH_MARKER + '\n[{"id": 1, "input": "x"'}]}
    code, pl = ProxyState(FakeLLM(), review=False).handle(broken)
    check(code == 200, "mảng đầu vào hỏng đi đường cũ, không vỡ")
    # the part after the array is kept when building a sub-batch
    msgs = batch_req({0: "a", 1: "b"}, extra_tail="\n\nGhi chú sau mảng")["messages"]
    new = _with_batch_items(msgs, [{"id": 1, "input": "b", "layout_label": "text"}])
    check(
        "Ghi chú sau mảng" in new[1]["content"] and '"a"' not in new[1]["content"] and split_batch(new[1]["content"])[1][0]["id"] == 1,
        "lô con giữ phần chữ sau mảng, chỉ còn mục được giữ lại",
    )
    check(msgs[1]["content"].count('"input"') == 2, "không sửa messages gốc")

    # review on: when the review changes the text, the memory stores the final version
    class Editor(FakeLLM):
        def complete(self, messages, **kw):
            text = "\n\n".join(str(m["content"]) for m in messages)
            if "BẢN NHÁP" in text:
                return text.rsplit("===", 1)[1].strip().replace("VI:", "SOÁT:"), {"prompt_tokens": 1, "completion_tokens": 1}
            return super().complete(messages, **kw)

    r = ProxyState(FakeLLM(), Editor(), review=True)
    code, pl = r.handle(batch_req({0: "hello"}))
    check(r.memory.get(source_key("hello")) == outputs_of(pl)["0"], "bộ nhớ lưu đúng bản cuối trả cho BabelDOC (sau soát)")


def http(url, body=None, token=None):
    req = urllib.request.Request(
        url,
        data=json.dumps(body).encode() if body is not None else None,
        headers={"Content-Type": "application/json", **({"Authorization": f"Bearer {token}"} if token else {})},
    )
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return resp.status, json.loads(resp.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def test_proxy_token(check):
    st = ProxyState(FakeLLM(), review=False, token="s3cret")
    with Proxy(st, port=0) as p:
        url = p.base_url + "/chat/completions"
        body = batch_req({0: "x"})
        check(http(url, body)[0] == 401, "không có token bị từ chối")
        check(http(url, body, "sai")[0] == 401, "token sai bị từ chối")
        check(http(p.base_url + "/models", None, "sai")[0] == 401, "GET cũng cần token")
        code, pl = http(url, body, "s3cret")
        check(code == 200 and outputs_of(pl) == {"0": "VI:x"}, "token đúng được phục vụ")
        check(st.stats["requests"] == 1, "request bị từ chối không được đếm và không tới LLM")
    st2 = ProxyState(FakeLLM(), review=False)
    with Proxy(st2, port=0) as p:
        check(http(p.base_url + "/chat/completions", batch_req({0: "x"}))[0] == 200, "không đặt token thì không kiểm")


# ---------- real pipeline through the stub ----------
WORK_CACHE = Path.home() / ".cache" / "babeldoc" / "working"


def work_dirs() -> set[str]:
    return set(p.name for p in WORK_CACHE.iterdir()) if WORK_CACHE.is_dir() else set()


def translate_cli(api_base: str, pdf: Path, out: Path, *extra: str) -> subprocess.CompletedProcess:
    env = {**os.environ, "OPENAI_API_KEY": "stub"}
    return subprocess.run(
        [
            sys.executable,
            "-m",
            "twinlex.cli",
            "translate",
            str(pdf),
            "--out",
            str(out),
            "--model",
            "openai/stub",
            "--api-base",
            api_base,
            "--env-file",
            os.devnull,
            *extra,
        ],
        capture_output=True,
        text=True,
        env=env,
        cwd=CORE,
    )


@pytest.mark.slow
@pytest.mark.parametrize(
    ("label", "extra"), [("có cache BabelDOC", []), ("--ignore-cache", ["--ignore-cache"])], ids=["cache", "ignore-cache"]
)
def test_pipeline_map(check, stub_llm, book, tmp_path, label, extra):
    import pymupdf

    out = tmp_path / f"{book.stem}-vi"
    pdf = book.pdf
    proc = translate_cli(stub_llm().url, pdf, out, "--pages", "1-2", "--no-review", *extra)
    check(proc.returncode == 0, f"[{label}] dịch xong (mã {proc.returncode})")
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check(
        result.get("paragraph_count", 0) > book.min_items_p12 and "paragraph_map_error" not in result,
        f"[{label}] result.json có paragraph_map và paragraph_count ({result.get('paragraph_count')})",
    )
    check(
        result.get("paragraph_map_llm_items") == 0,
        f"[{label}] lượt lấy bản đồ không gọi LLM (llm_items={result.get('paragraph_map_llm_items')})"
        if extra
        else f"[{label}] lượt lấy bản đồ không gọi LLM ({result.get('paragraph_map_llm_items')})",
    )
    names = sorted(p.name for p in out.iterdir())
    check(
        not any(".debug." in n or "decompressed" in n or n.startswith(".map-work") for n in names),
        f"[{label}] thư mục kết quả không có file debug hay thư mục tạm: {names}",
    )
    check(
        {book.out_name("mono"), "paragraphs.json", "translations.json"} <= set(names),
        f"[{label}] tên file kết quả giữ nguyên và có paragraphs.json, translations.json",
    )
    check(
        [Path(p).name for p in result["outputs"]] == [book.out_name("mono")] and not any(".dual." in n for n in names),
        f"[{label}] result.outputs chỉ có PDF tiếng Việt, không có PDF song ngữ",
    )
    with pymupdf.open(str(out / book.out_name("mono"))) as mono:
        text = "".join(p.get_text() for p in mono)
    check("paragraph[" not in text and "pagenumber:" not in text, f"[{label}] PDF kết quả không có chữ gỡ lỗi")
    data = parmap.read_map(out)
    recs = data["paragraphs"]
    ids = [r["id"] for r in recs]
    check(len(set(ids)) == len(ids), f"[{label}] mã đoạn không trùng ({len(ids)} đoạn)")
    check(all(0 <= v <= 1 for r in recs for b in [r["src_box"], *r["dst_boxes"]] for v in b), f"[{label}] mọi khung nằm trong 0..1")
    check(
        all(b[0] < b[2] and b[1] < b[3] for r in recs for b in [r["src_box"], *r["dst_boxes"]]), f"[{label}] mọi khung có diện tích dương"
    )
    check(
        {r["page"] for r in recs} == {1, 2} and all(r["dst_text"] and r["src_text"] for r in recs),
        f"[{label}] chỉ có trang 1 và 2, mọi đoạn có chữ gốc và chữ dịch",
    )
    mem = TranslationMemory(out / "translations.json")
    check(
        mem.load() and all(r["source_key"] in mem.sources() for r in recs),
        f"[{label}] mọi source_key của bản đồ có trong translations.json",
    )
    check(all(f"p{r['page']}-" in r["id"] for r in recs), f"[{label}] mã đoạn khớp số trang")
    with pymupdf.open(str(pdf)) as src:
        bad = 0
        for r in recs:
            page = src[r["page"] - 1]
            x0, y0, x1, y1 = r["src_box"]
            clip = pymupdf.Rect(x0 * page.rect.width, y0 * page.rect.height, x1 * page.rect.width, y1 * page.rect.height)
            have = set(re.findall(r"[a-z]{4,}", page.get_text("text", clip=clip).lower()))
            want = set(re.findall(r"[a-z]{4,}", r["src_text"].lower()))
            if want and len(have & want) / len(want) < 0.5:
                bad += 1
        check(bad <= max(1, len(recs) // 20), f"[{label}] chữ gốc khớp chữ của PDF trong khung ({len(recs) - bad}/{len(recs)})")


@pytest.mark.slow
def test_pages_from_three(check, stub_llm, book, tmp_path):
    """Translate from page 3: the IL holds only the selected pages, the page number must be 3, not 1."""
    import pymupdf

    out = tmp_path / f"{book.stem}-vi"
    # A file name of its own: the map pass names its BabelDOC working dir `<stem>.map-<id>` in the machine-wide
    # ~/.cache/babeldoc/working, so the last check can tell this run's dir from those of runs going on at the same time.
    pdf = tmp_path / f"pages-from-three-{uuid.uuid4().hex[:8]}.pdf"
    shutil.copyfile(book.pdf, pdf)
    proc = translate_cli(stub_llm().url, pdf, out, "--pages", "3", "--no-review", "--no-toc", "--ignore-cache")
    recs = (parmap.read_map(out) or {"paragraphs": []})["paragraphs"]
    check(
        proc.returncode == 0
        and len(recs) > book.min_items_p3
        and {r["page"] for r in recs} == {3}
        and all(r["id"].startswith("p3-") for r in recs),
        f"--pages 3: mọi đoạn ở trang 3 ({sorted({r['page'] for r in recs})})",
    )
    with pymupdf.open(str(pdf)) as src:
        page = src[2]
        bad = 0
        for r in recs:
            x0, y0, x1, y1 = r["src_box"]
            clip = pymupdf.Rect(x0 * page.rect.width, y0 * page.rect.height, x1 * page.rect.width, y1 * page.rect.height)
            have = set(re.findall(r"[a-z]{4,}", page.get_text("text", clip=clip).lower()))
            want = set(re.findall(r"[a-z]{4,}", r["src_text"].lower()))
            if want and not (have & want):
                bad += 1
    check(bad <= max(1, len(recs) // 20), f"--pages 3: chữ gốc khớp chữ trang 3 trong khung ({len(recs) - bad}/{len(recs)})")
    check(
        not any(n.startswith(f"{pdf.stem}.map-") for n in work_dirs()),
        "không còn thư mục làm việc của lượt lấy bản đồ trong ~/.cache/babeldoc/working",
    )


@pytest.mark.slow
def test_toc_map(check, stub_llm, tmp_path):
    """Map of a contents page: a contents page rebuilt by tocpage, rows in place of BabelDOC's paragraphs."""
    api_base = stub_llm().url
    tmp = tmp_path
    pdf = tmp / "toc-doc.pdf"
    shutil.copyfile(FIXTURES / "toc.pdf", pdf)  # toc.build_source("ragged")
    out = tmp / "toc-doc-vi"
    proc = translate_cli(api_base, pdf, out, "--ignore-cache")
    check(proc.returncode == 0, f"[mục lục] dịch xong (mã {proc.returncode})")
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    recs = (parmap.read_map(out) or {"paragraphs": []})["paragraphs"]
    check(result.get("toc", {}).get("pages") == [1], f"[mục lục] trang 1 được dựng lại (toc={result.get('toc')})")
    check("rows" not in result.get("toc", {}), "[mục lục] hàng của bản đồ không lọt vào result.json")
    rows = [r for r in recs if r["kind"] == "toc"]
    check(
        len(rows) >= 10 and all(r["kind"] == "toc" for r in recs if r["page"] == 1),
        f"[mục lục] trang 1 chỉ có đoạn toc, không còn đoạn body ({len(rows)} hàng)",
    )
    check(
        any(r["src_text"] == "Introduction" and r["source_key"] == source_key("Introduction") for r in rows),
        "[mục lục] hàng 'Introduction': source_key theo tên mục",
    )
    merged_doc = toc.build_source("merged")  # section number stuck in the title cell: "1 Introduction"
    pdf2 = tmp / "toc-merged.pdf"
    merged_doc.save(str(pdf2))
    out2 = tmp / "toc-merged-vi"
    check(translate_cli(api_base, pdf2, out2, "--ignore-cache").returncode == 0, "[mục lục dính số] dịch xong")
    rows2 = [r for r in (parmap.read_map(out2) or {"paragraphs": []})["paragraphs"] if r["kind"] == "toc"]
    check(
        any(
            r["src_text"] == "1 Introduction" and r["dst_text"].startswith("1 ") and r["source_key"] == source_key("Introduction")
            for r in rows2
        ),
        "[mục lục dính số] hàng '1 Introduction': số mục tách khỏi chữ nguồn proxy khóa theo",
    )
    check(
        all(r["src_box"] == r["dst_boxes"][0] and 0 <= r["src_box"][0] < r["src_box"][2] <= 1 for r in rows),
        "[mục lục] khung hợp lệ, hai bên cùng khung",
    )
    check(len({r["id"] for r in recs}) == len(recs), "[mục lục] mã đoạn không trùng")


@pytest.mark.samples
@pytest.mark.slow
def test_image_map(check, stub_llm, sample, tmp_path):
    """Map of image pages (slides); skips the image-page checks on machines without Apple Vision, like the old script."""
    slides = sample("slides/opus-effort-levels.pdf")
    out = tmp_path / "slides-vi"
    proc = translate_cli(stub_llm().url, slides, out, "--ignore-cache")
    check(proc.returncode == 0, f"[trang ảnh] dịch xong (mã {proc.returncode})")
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    recs = (parmap.read_map(out) or {"paragraphs": []})["paragraphs"]
    if not result.get("image_pages"):
        pytest.skip("máy không có Apple Vision: bỏ qua kiểm trang ảnh")
    check(len(recs) > 10 and all(r["kind"] == "image" for r in recs), f"[trang ảnh] mọi đoạn là image ({len(recs)} khối)")
    check({r["page"] for r in recs} <= set(result["image_pages"]), "[trang ảnh] chỉ có trang ảnh")
    check(
        all(0 <= v <= 1 for r in recs for v in r["src_box"]) and all(r["dst_text"] and "<b>" not in r["dst_text"] for r in recs),
        "[trang ảnh] khung trong 0..1, chữ dịch không còn thẻ <b>",
    )
    check(
        result.get("paragraph_count") == len(recs) and "paragraph_map_llm_items" not in result,
        "[trang ảnh] toàn trang ảnh không chạy lượt IL",
    )
    mem = TranslationMemory(out / "translations.json")
    check(mem.load() and all(r["source_key"] in mem.sources() for r in recs), "[trang ảnh] source_key của khối có trong translations.json")


@pytest.mark.samples
@pytest.mark.slow
def test_mixed_map(check, stub_llm, sample, tmp_path):
    """Mixed document: 2 BERT pages and 1 slide."""
    import pymupdf

    slides = sample("slides/opus-effort-levels.pdf")
    mixed = tmp_path / "mixed.pdf"
    with pymupdf.open(str(sample("bert/bert.pdf"))) as bert, pymupdf.open(str(slides)) as sl:
        merged = pymupdf.open()
        merged.insert_pdf(bert, from_page=0, to_page=1)
        merged.insert_pdf(sl, from_page=0, to_page=0)
        merged.save(str(mixed))
    out = tmp_path / "mixed-vi"
    proc = translate_cli(stub_llm().url, mixed, out, "--ignore-cache")
    check(proc.returncode == 0, f"[trộn] dịch xong (mã {proc.returncode})")
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    recs = (parmap.read_map(out) or {"paragraphs": []})["paragraphs"]
    if result.get("image_pages") == [3]:
        kinds = {(r["page"], r["kind"]) for r in recs}
        check(
            {p for p, k in kinds if k == "body"} == {1, 2} and {p for p, k in kinds if k == "image"} == {3},
            f"[trộn] trang 1-2 là body, trang 3 là image ({sorted(kinds)})",
        )
        check(
            result.get("paragraph_map_llm_items") == 0 and len({r["id"] for r in recs}) == len(recs),
            "[trộn] lượt IL không gọi LLM, mã đoạn không trùng",
        )
