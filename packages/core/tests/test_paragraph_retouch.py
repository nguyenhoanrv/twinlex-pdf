"""Test the repair of shrunk headings and reference lists (packages/core/src/twinlex/paragraph_retouch.py) on self-built PDFs.

  uv run pytest -q packages/core/tests/test_paragraph_retouch.py

The source page has a 14 pt bold heading only as wide as its English text, a body paragraph and a reference list whose URLs are links
underlined with vector strokes. The "BabelDOC output" is drawn the way BabelDOC 0.7.1 really lays these out (checked on a real run): the
Vietnamese heading shrunk to 9 pt on two lines inside the narrow box, the references merged into one reflowed paragraph, the underline
strokes left at their old positions and every link dropped.
"""

from pathlib import Path
from types import SimpleNamespace
from typing import cast

import pymupdf
import pypdfium2 as pdfium
import pytest

from twinlex import paragraph_retouch, resource_path
from twinlex.paragraph_retouch import is_reference_entry, is_reference_list, reference_ids, retouch, to_box
from twinlex.pipeline.steps import retouch as retouch_step

W, H = 612, 792
HEADING = "Find affected keys"
HEADING_VI = "Tìm các khóa bị ảnh hưởng"
BODY = "When a server is added or removed, a fraction of data needs to be redistributed. " * 3
BODY_VI = "Khi thêm hoặc xóa một máy chủ, một phần dữ liệu cần được phân phối lại cho các nút. " * 3
REFS = [
    ("[1] Consistent hashing: ", "https://en.wikipedia.org/wiki/Consistent_hashing"),
    ("[2] Dynamo: Amazon's Key-value Store: ", "https://www.allthingsdistributed.com/files/amazon-dynamo-sosp2007.pdf"),
    ("[3] Cassandra: ", "http://www.cs.cornell.edu/Projects/ladis2009/papers/Lakshman-ladis2009.PDF"),
]
REF_TOP = 260
NOTO = str(resource_path("data", "fonts", "NotoSerif-Regular.ttf"))


def _ref_lines(page: pymupdf.Page | None) -> tuple[pymupdf.Rect, list[pymupdf.Rect]]:
    """Draws (when `page` is given) the reference list one entry per line; returns its box and the link boxes."""
    y, links = REF_TOP, []
    for label, url in REFS:
        x = 72 + pymupdf.get_text_length(label, fontname="tiro", fontsize=10)
        link = pymupdf.Rect(x, y, x + pymupdf.get_text_length(url, fontname="tiro", fontsize=10), y + 13)
        if page is not None:
            page.insert_text((72, y + 10), label, fontname="tiro", fontsize=10)
            page.insert_text((x, y + 10), url, fontname="tiro", fontsize=10, color=(0.1, 0.2, 0.8))
            page.draw_line((link.x0, link.y1 - 1.5), (link.x1, link.y1 - 1.5), color=(0.1, 0.2, 0.8), width=0.6)
            page.insert_link({"kind": pymupdf.LINK_URI, "from": link, "uri": url})
        links.append(link)
        y += 16
    return pymupdf.Rect(72, REF_TOP, max(r.x1 for r in links), y), links


def build(tmp: Path, *, blocker: bool = False, heading_size: float = 9) -> tuple[Path, Path, list[dict]]:
    """Source PDF, BabelDOC-like output and the paragraph-map records. `blocker`: a box right of the heading on the output page."""
    src = pymupdf.open()
    sp = src.new_page(width=W, height=H)
    sp.insert_text((72, 150), HEADING, fontname="tibo", fontsize=14)
    heading_src = pymupdf.Rect(72, 150 - 14 * 0.9, 72 + pymupdf.get_text_length(HEADING, fontname="tibo", fontsize=14), 150 + 14 * 0.25)
    body_src = pymupdf.Rect(72, 170, 540, 240)
    sp.insert_textbox(body_src, BODY, fontname="tiro", fontsize=11)
    refs_src, _ = _ref_lines(sp)
    src_path = tmp / "book.pdf"
    src.save(str(src_path))

    out = pymupdf.open()
    op = out.new_page(width=W, height=H)
    op.insert_font(fontname="noto", fontfile=NOTO)
    op.insert_text((72, 145), "Tìm các khóa bị ảnh", fontname="noto", fontsize=heading_size)  # BabelDOC's shrunk, wrapped heading
    op.insert_text((72, 145 + heading_size * 1.3), "hưởng", fontname="noto", fontsize=heading_size)
    heading_dst = pymupdf.Rect(72, 145 - heading_size, heading_src.x1, 145 + heading_size * 1.6)
    op.insert_textbox(body_src, BODY_VI, fontname="noto", fontsize=10)
    refs_dst = pymupdf.Rect(72, REF_TOP - 4, 540, REF_TOP + 34)
    merged = " ".join(f"{label}{url}" for label, url in REFS)
    op.insert_textbox(refs_dst, merged, fontname="noto", fontsize=10)  # one reflowed paragraph, no links
    for _, link in zip(REFS, _ref_lines(None)[1]):  # underline strokes left at their old positions
        op.draw_line((link.x0, link.y1 - 1.5), (link.x1, link.y1 - 1.5), color=(0.1, 0.2, 0.8), width=0.6)
    if blocker:
        op.draw_rect(pymupdf.Rect(230, 128, 300, 152), color=(0, 0, 0), fill=(0.8, 0.8, 0.8))
    mono = tmp / "book.vi.mono.pdf"
    out.save(str(mono))

    def rec(i: int, label: str, s: pymupdf.Rect, dst: pymupdf.Rect, src_text: str, dst_text: str) -> dict:
        return {
            "id": f"p1-0{i}-x",
            "page": 1,
            "kind": "body",
            "layout_label": label,
            "src_box": to_box(sp, s),
            "dst_boxes": [to_box(op, dst)],
            "src_text": src_text,
            "dst_text": dst_text,
            "source_key": f"k{i}",
            "src_raw": src_text,
            "dst_raw": dst_text,
        }

    records = [
        rec(1, "title", heading_src, heading_dst, HEADING, HEADING_VI),
        rec(2, "plain text", body_src, body_src, BODY.strip(), BODY_VI.strip()),
        rec(3, "plain text", refs_src, refs_dst, " ".join(f"{a}{b}" for a, b in REFS), merged),
    ]
    return src_path, mono, records


def spans_in(page: pymupdf.Page, rect: pymupdf.Rect) -> list[dict]:
    return [
        s
        for b in cast(dict, page.get_text("dict", clip=rect))["blocks"]
        for line in b.get("lines", [])
        for s in line["spans"]
        if s["text"].strip()
    ]


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("[1] Consistent hashing: https://en.wikipedia.org/wiki/Consistent_hashing", True),
        ("[1] A: https://a.org/x [2] B: www.b.com/y", True),
        ("See https://example.com for details.", False),
        ("The results [1] and [2] agree with earlier work at https://a.org and https://b.org.", False),  # cites mid-sentence
        ("[3] Smith, J. Distributed systems. 2007.", False),  # no URL: only inside a references section
        ("[1] A: https://a.org/x [3] B: www.b.com/y", False),  # not numbered consecutively
        ("[1] A: https://a.org/x [2] B has no link at all", False),  # an entry without a URL
        ("[1] " + "long text " * 50 + "https://a.org", False),  # far too long for one entry
    ],
)
def test_is_reference_list(text, expected):
    assert is_reference_list(text) is expected


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("Smith, J. and Lee, K. Distributed systems. ACM, 2007.", True),
        ("[3] Dynamo: Amazon's key-value store.", True),
        ("12. Vaswani et al. Attention is all you need.", True),
        ("Available at doi:10.1145/1294261.1294281", True),
        ("We thank the reviewers for their comments.", False),
    ],
)
def test_is_reference_entry(text, expected):
    assert is_reference_entry(text) is expected


def _section_doc(contents_entry: bool = False, two_columns: bool = False) -> tuple[pymupdf.Document, list[dict]]:
    """A source page with a bold "References" heading, two entries without URLs, then an "Appendix" heading and a paragraph."""
    doc = pymupdf.open()
    page = doc.new_page(width=W, height=H)
    lines: list[tuple[str, str, float, float, str, str]] = []  # id, text, x, y, font, label
    if contents_entry:
        lines.append(("toc", "References", 72, 80, "tiro", "plain text"))
        lines.append(("pre", "Released in 2019 under a free licence.", 72, 100, "tiro", "plain text"))
    x = 330 if two_columns else 72
    lines += [
        ("left", "In 2019 we measured the latency of every node.", 72, 240, "tiro", "plain text"),
        ("head", "References", x, 200, "tibo", "title"),
        ("e1", "Smith, J. Distributed systems. ACM, 2007.", x, 220, "tiro", "plain text"),
        ("e2", "Lee, K. Hashing at scale. VLDB, 2011.", x, 240 if not two_columns else 260, "tiro", "plain text"),
        ("app", "Appendix", x, 300, "tibo", "title"),
        ("after", "Proof of Lemma 1, first given in 2015.", x, 320, "tiro", "plain text"),
    ]
    if not two_columns:
        lines = [line for line in lines if line[0] != "left"]
    records = []
    for rid, text, x0, y, font, label in lines:
        size = 10
        page.insert_text((x0, y), text, fontname=font, fontsize=size)
        rect = pymupdf.Rect(x0, y - size, x0 + pymupdf.get_text_length(text, fontname=font, fontsize=size), y + 3)
        records.append({"id": rid, "page": 1, "kind": "body", "layout_label": label, "src_box": to_box(page, rect), "src_text": text})
    return doc, records


@pytest.mark.parametrize(
    ("line", "expected"),
    [
        ("References", True),
        ("7 References", True),
        ("Reference materials", True),
        ("Bibliography:", True),
        ("参考文献", True),
        ("Tài liệu tham khảo", True),
        ("References ........ 12", False),  # a contents-page entry
        ("References to prior work are given below", False),
    ],
)
def test_reference_heading_pattern(line, expected):
    assert bool(paragraph_retouch.REF_HEADING_RE.fullmatch(line)) is expected


def test_reference_section_found_from_its_heading():
    doc, records = _section_doc()
    assert reference_ids(doc, records) == {"e1", "e2"}  # not the heading, not what follows "Appendix"


def test_contents_entry_is_not_a_references_heading():
    doc, records = _section_doc(contents_entry=True)
    assert reference_ids(doc, records) == {"e1", "e2"}  # the plain "References" line of a contents list starts nothing


def test_reference_section_stays_in_its_column():
    doc, records = _section_doc(two_columns=True)
    assert reference_ids(doc, records) == {"e1", "e2"}  # the left column's paragraph below the heading's y is not an entry


def test_shrunk_heading_is_redrawn_at_source_size(tmp_path):
    src, output, records = build(tmp_path)
    updated, report = retouch(src, output, records)
    assert report["headings"] == [1]
    page = pymupdf.open(str(output))[0]
    spans = [s for s in spans_in(page, pymupdf.Rect(60, 120, 560, 160)) if "Tìm" in s["text"] or "hưởng" in s["text"]]
    assert ["".join(s["text"] for s in spans)] == [HEADING_VI]  # one line, the shrunk two-line version is gone
    assert all(abs(s["size"] - 14) < 0.1 and "Bold" in s["font"] for s in spans)
    box = updated[0]["dst_boxes"][0]
    assert box[2] > records[0]["src_box"][2] + 0.05  # widened past the English heading's box
    assert box[3] < records[1]["src_box"][1]  # still above the next paragraph
    assert updated[1] == records[1]  # other paragraphs untouched


def test_heading_shrinks_or_wraps_before_an_obstacle(tmp_path):
    src, output, records = build(tmp_path, blocker=True)
    updated, report = retouch(src, output, records)
    assert report["headings"] == [1]
    page = pymupdf.open(str(output))[0]
    spans = [s for s in spans_in(page, pymupdf.Rect(60, 120, 560, 168)) if s["font"].startswith("NotoSerif-Bold")]
    assert spans and all(s["bbox"][2] <= 230 for s in spans)  # nothing drawn into the grey box
    assert all(s["size"] >= 14 * 0.8 - 0.01 for s in spans)
    assert "".join(s["text"] for s in spans).replace(" ", "") == HEADING_VI.replace(" ", "")


def test_heading_close_to_source_size_is_left_alone(tmp_path):
    src, output, records = build(tmp_path, heading_size=13)
    records = records[:2]  # heading and body only
    before = output.read_bytes()
    updated, report = retouch(src, output, records)
    assert report == {"headings": [], "references": [], "skipped": []}
    assert updated == records
    assert output.read_bytes() == before


def test_reference_list_restored_from_source(tmp_path):
    src, output, records = build(tmp_path)
    updated, report = retouch(src, output, records)
    assert report["references"] == [1]
    page = pymupdf.open(str(output))[0]
    refs_src, links = _ref_lines(None)
    lines = [s["text"].strip() for s in spans_in(page, refs_src)]
    assert lines == [part for label, url in REFS for part in (label.strip(), url)]  # one entry per line, as in the source
    assert sorted(link["uri"] for link in page.get_links()) == sorted(url for _, url in REFS)
    # one underline per URL: the strokes BabelDOC left behind are gone, only the copied source ones remain
    strokes = [d["rect"] for d in page.get_drawings() if refs_src.y0 <= d["rect"].y0 <= refs_src.y1]
    assert sorted(round(r.y0) for r in strokes) == sorted(round(link.y1 - 1.5) for link in links)
    # and the region looks like the source: nothing of the reflowed paragraph left over
    shown = page.get_pixmap(dpi=96, clip=refs_src, colorspace=pymupdf.csGRAY).samples
    original = pymupdf.open(str(src))[0].get_pixmap(dpi=96, clip=refs_src, colorspace=pymupdf.csGRAY).samples
    assert sum(abs(a - b) > 32 for a, b in zip(shown, original)) == 0
    rec = updated[2]
    assert rec["dst_boxes"] == [rec["src_box"]] and rec["dst_text"] == rec["src_text"]
    assert rec["dst_raw"] == records[2]["dst_raw"]  # the machine translation stays: memory and the edit box compare against it


def test_restored_references_bring_no_hidden_text_of_the_source_page(tmp_path):
    """Clipped text is still text: the app's text layer, search and selections would find the English page under the translation."""
    src, output, records = build(tmp_path)
    first = {**records[2], "id": "p1-04-x", "source_key": "k4"}
    first["src_box"] = [*first["src_box"][:3], records[2]["src_box"][1] + 16 / H]  # the first entry as a paragraph of its own
    rest = {**records[2], "src_box": [records[2]["src_box"][0], records[2]["src_box"][1] + 16 / H, *records[2]["src_box"][2:]]}
    _, report = retouch(src, output, [*records[:2], first, rest])
    assert report["references"] == [1, 1]
    pdf = pdfium.PdfDocument(str(output))
    text = pdf[0].get_textpage().get_text_range()
    pdf.close()
    assert "fraction of data" not in text and HEADING not in text
    assert all(text.count(url) == 1 for _, url in REFS)


def test_outline_and_links_into_the_page_survive(tmp_path):
    """Citations on another page point at the reference list, and the outline points at the page: both must still work."""
    src, output, records = build(tmp_path)
    toc = [[1, "References", 1], [1, "End", 2]]
    for path in (src, output):
        doc = pymupdf.open(str(path))
        page = doc.new_page(width=doc[0].rect.width, height=H)
        page.insert_link({"kind": pymupdf.LINK_GOTO, "from": pymupdf.Rect(72, 72, 120, 84), "page": 0, "to": pymupdf.Point(72, REF_TOP)})
        doc.set_toc(toc)
        doc.save(str(path) + ".tmp")
        doc.close()
        Path(str(path) + ".tmp").replace(path)
    updated, report = retouch(src, output, records)
    assert report["references"] == [1]
    with pymupdf.open(str(output)) as doc:
        assert doc.get_toc() == toc
        assert [link["page"] for link in doc[1].get_links()] == [0]


def test_hand_edited_reference_keeps_its_translation(tmp_path):
    src, output, records = build(tmp_path)
    before = spans_in(pymupdf.open(str(output))[0], pymupdf.Rect(60, REF_TOP - 4, 560, REF_TOP + 34))
    updated, report = retouch(src, output, records, keep={records[2]["source_key"]})
    assert report["references"] == [] and updated[2] == records[2]
    after = spans_in(pymupdf.open(str(output))[0], pymupdf.Rect(60, REF_TOP - 4, 560, REF_TOP + 34))
    assert [s["text"] for s in after] == [s["text"] for s in before]


def test_italic_or_formula_heading_is_left_alone(tmp_path):
    src, output, records = build(tmp_path)
    doc = pymupdf.open(str(src))
    doc[0].insert_text((72 + 140, 150), "x", fontname="tiit", fontsize=14)  # an italic variable on the heading's line
    doc.save(str(src) + ".tmp")
    doc.close()
    Path(str(src) + ".tmp").replace(src)
    records[0]["src_box"][2] = 0.5  # the box now covers the variable too
    _, report = retouch(src, output, records)
    assert report["headings"] == []


def test_change_that_would_hit_a_neighbour_is_skipped(tmp_path):
    """A line of the next paragraph sits where the source reference list will be drawn: the list is left as BabelDOC made it."""
    src, output, records = build(tmp_path)
    doc = pymupdf.open(str(output))
    doc[0].insert_text((300, REF_TOP + 44), "neighbour", fontname="tiro", fontsize=10)
    doc.save(str(output) + ".tmp")
    doc.close()
    Path(str(output) + ".tmp").replace(output)
    updated, report = retouch(src, output, records)
    assert report["references"] == [] and report["skipped"] == [1]
    assert report["headings"] == [1]  # the rest of the page is still fixed
    assert updated[2] == records[2]
    assert "neighbour" in pymupdf.open(str(output))[0].get_text()


def test_failure_while_writing_leaves_the_output_alone(tmp_path, monkeypatch):
    src, output, records = build(tmp_path)
    before = output.read_bytes()

    def broken(*_args, **_kwargs):
        raise RuntimeError("disk full")

    monkeypatch.setattr(paragraph_retouch.os, "replace", broken)
    with pytest.raises(RuntimeError):
        retouch(src, output, records)
    assert output.read_bytes() == before
    assert sorted(p.name for p in tmp_path.iterdir()) == sorted(["book.pdf", output.name])  # no temp files left


def test_page_count_mismatch_leaves_outputs_alone(tmp_path):
    src, output, records = build(tmp_path)
    doc = pymupdf.open(str(output))
    doc.new_page(width=W, height=H)
    doc.saveIncr()
    doc.close()
    before = output.read_bytes()
    updated, report = retouch(src, output, records, progress_log=lambda _m: None)
    assert updated == records and report == {"headings": [], "references": [], "skipped": []}
    assert output.read_bytes() == before


def _ctx(tmp_path, outputs, *, retouch: bool = True, scanned: bool = False):
    pdf = tmp_path / "book.pdf"
    return SimpleNamespace(
        opts=SimpleNamespace(retouch=retouch),
        pdf=pdf,
        source=tmp_path / "book.ocr.pdf" if scanned else pdf,
        result=SimpleNamespace(outputs=[str(p) for p in outputs]),
        progress=SimpleNamespace(log=lambda _m: None),
        timing={},
        overrides={},
    )


@pytest.mark.parametrize("kwargs", [{"retouch": False}, {"scanned": True}])
def test_step_skips_when_off_or_scanned(tmp_path, kwargs):
    _, output, records = build(tmp_path)
    before = output.read_bytes()
    assert retouch_step.run(_ctx(tmp_path, [output], **kwargs), records) is records  # pyright: ignore[reportArgumentType] - a minimal stand-in context
    assert output.read_bytes() == before


def test_step_failure_keeps_the_records(tmp_path):
    _, output, records = build(tmp_path)
    (tmp_path / "book.pdf").unlink()  # the source is gone: the step fails and only logs
    assert retouch_step.run(_ctx(tmp_path, [output]), records) is records  # pyright: ignore[reportArgumentType] - a minimal stand-in context
