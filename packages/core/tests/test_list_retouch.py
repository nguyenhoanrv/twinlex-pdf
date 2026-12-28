"""Test that a list BabelDOC shrank is drawn again at one size, where the source has its numbers and texts.

uv run pytest -q packages/core/tests/test_list_retouch.py
"""

import pymupdf

from twinlex import resource_path
from twinlex.paragraph_retouch import retouch, to_box

ITEMS = [("Research", "Nghiên cứu"), ("Personas", "Chân dung"), ("Journeys", "Hành trình dài của người dùng")]


def pdfs(tmp_path, *, leaders: bool = False, small: float = 6.0):
    """The source, BabelDOC's output of it (the last item shrunk to `small`) and the paragraph records."""
    src, out = pymupdf.open(), pymupdf.open()
    records = []
    a, b = src.new_page(), out.new_page()
    serif = str(resource_path("data", "fonts", "NotoSerif-Regular.ttf"))
    measure = pymupdf.Font(fontfile=serif)
    for i, (english, vietnamese) in enumerate(ITEMS):
        y = 100 + i * 20
        tail = f" {'.' * 70} {i + 7}" if leaders else ""
        a.insert_text((60, y), str(i + 1))
        a.insert_text((80, y), english + tail)
        size = small if i == 2 else 11.0
        b.insert_text((60, y), f"{i + 1} {vietnamese}", fontsize=size, fontname="vi", fontfile=serif)
        src_box = pymupdf.Rect(59, y - 10, a.get_text("words")[-1][2] + 1, y + 3)
        dst_box = pymupdf.Rect(59, y - 10, 61 + measure.text_length(f"{i + 1} {vietnamese}", fontsize=size), y + 3)
        records.append(
            {
                "id": f"p{i}",
                "page": 1,
                "kind": "body",
                "layout_label": "plain text",
                "src_box": to_box(a, src_box),
                "dst_boxes": [to_box(b, dst_box)],
                "src_text": f"{i + 1} {english}{tail}",
                "dst_text": f"{i + 1} {vietnamese}",
                "source_key": f"k{i}",
            }
        )
    src.save(tmp_path / "src.pdf")
    out.save(tmp_path / "out.pdf")
    return tmp_path / "src.pdf", tmp_path / "out.pdf", records


def spans(path) -> list[dict]:
    with pymupdf.open(path) as doc:
        return [s for b in doc[0].get_text("dict")["blocks"] for line in b.get("lines", []) for s in line["spans"] if s["text"].strip()]


def test_a_shrunk_list_is_redrawn_at_one_size(check, tmp_path):
    source, output, records = pdfs(tmp_path)
    updated, report = retouch(source, output, records)
    drawn = spans(output)
    check(report.get("lists") == [1, 1, 1], f"cả danh sách được vẽ lại ({report})")
    check({round(s["size"], 1) for s in drawn} == {11.0}, f"một cỡ chữ, đúng cỡ gốc ({[s['size'] for s in drawn]})")
    texts = [s for s in drawn if len(s["text"]) > 2]
    check([s["text"] for s in texts] == [v for _, v in ITEMS], f"đủ chữ ({[s['text'] for s in texts]})")
    check(all(abs(s["origin"][0] - 80) < 0.1 for s in texts), "chữ thẳng cột của bản gốc")
    check(updated[2]["dst_boxes"] != records[2]["dst_boxes"], "bản đồ đoạn theo khung mới")


def test_contents_lines_keep_their_leader_and_page_number(check, tmp_path):
    source, output, records = pdfs(tmp_path, leaders=True)
    with pymupdf.open(source) as doc:
        ends = sorted(round(w[2]) for w in doc[0].get_text("words") if w[4] in ("7", "8", "9") and w[0] > 90)
    retouch(source, output, records)
    with pymupdf.open(output) as doc:
        words = doc[0].get_text("words")
    numbers = sorted(round(w[2]) for w in words if w[4] in ("7", "8", "9"))
    check(numbers == ends, f"số trang kết thúc đúng chỗ bản gốc ({numbers} / {ends})")
    check(sum(1 for w in words if w[4].startswith("...")) >= 2, "có chấm dẫn")


def test_an_even_list_is_left_as_babeldoc_drew_it(check, tmp_path):
    source, output, records = pdfs(tmp_path, small=11.0)
    before = output.read_bytes()
    _, report = retouch(source, output, records)
    check("lists" not in report and output.read_bytes() == before, "không mục nào bị thu nhỏ thì không đụng")
