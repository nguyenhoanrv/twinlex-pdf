"""Test the dedicated route for contents pages (packages/core/src/twinlex/tocpage) with self-built PDFs, without calling a real LLM.

  uv run pytest -q packages/core/tests/test_toc_page.py
  TOC_CHECK_PDF=book.pdf TOC_CHECK_PAGES=7 uv run pytest -q packages/core/tests/test_toc_page.py -k real_pdf -s   # a real PDF
  TOC_CHECK_KEEP=DIR uv run pytest -q packages/core/tests/test_toc_page.py -k scenario                           # keep redrawn page images

Scenarios on self-built PDFs: a contents list with page numbers right after the titles (like the sample book), one with right-aligned page
numbers, one with titles wrapping onto a second line. Each scenario must: be recognized as contents, be rebuilt with longer Vietnamese
titles while section numbers stay the same, page numbers do not overlap titles, all text stays inside the page; then be swapped into fake
output PDF. Prose pages and numeric table pages must not be misrecognized. If `TOC_CHECK_PDF` is set, it also prints the
recognized pages of that PDF (and checks the pages in `TOC_CHECK_PAGES`, 1-based, comma-separated). The prebuilt PDFs live in
packages/core/tests/support/toc.py; the part on the real guidebook needs samples/ja (marker `samples`).
"""

import json
import math
import os
import tempfile
from pathlib import Path
from types import SimpleNamespace

import pymupdf
import pytest

from support.paths import TEST_FIXTURES
from support.toc import CHAPTERS, LEADER_KINDS, VI, build_source
from twinlex.review import ProxyState
from twinlex.tocpage import find_toc_pages
from twinlex.tocpage.detect import parse_page
from twinlex.tocpage.render import apply_to_mono, build_pages
from twinlex.tocpage.translate import translate_page

KINDS = ("ragged", "aligned", "wrapped", "merged", "bottom", "leaders", "leadersame", "vdots", "vdash")


def build_prose() -> pymupdf.Document:
    doc = pymupdf.open()
    page = doc.new_page(width=576, height=648)
    text = "Gradient descent updates the parameters step by step. " * 90
    page.insert_textbox(pymupdf.Rect(60, 80, 516, 600), text, fontname="tiro", fontsize=10)
    return doc


def build_table() -> pymupdf.Document:
    doc = pymupdf.open()
    page = doc.new_page(width=576, height=648)
    y = 100
    for name, a in [
        ("Alpha method", "93"),
        ("Beta method", "12"),
        ("Gamma method", "57"),
        ("Delta method", "8"),
        ("Epsilon method", "71"),
        ("Zeta method", "40"),
        ("Eta method", "3"),
    ]:
        page.insert_text((60, y), name, fontname="tiro", fontsize=10)
        page.insert_text((200, y), a, fontname="tiro", fontsize=10)
        y += 15
    return doc


def fake_state():
    def complete(messages, **_):
        request = messages[0]["content"]
        items = json.loads(request.split("## Here is the input:", 1)[1])
        return json.dumps([{"id": it["id"], "output": VI.get(it["input"], it["input"])} for it in items], ensure_ascii=False), {}

    return ProxyState(SimpleNamespace(complete=complete, model="fake"), review=False)


def words(page) -> list[tuple]:
    return page.get_text("words")


@pytest.mark.parametrize("kind", KINDS)
def test_scenario(check, kind: str) -> None:
    print(f"kịch bản: {kind}")
    src = build_source(kind)
    toc = parse_page(src[0], 0)
    check(toc is not None, "nhận ra là trang mục lục")
    if toc is None:
        return
    check(len(toc.entries) == len(CHAPTERS) + (1 if kind == "wrapped" else 0), f"đủ {len(toc.entries)} mục")
    check({h.title for h in toc.headings} == {"Contents", "contents"}, "tiêu đề Contents và chữ đầu trang tách riêng")
    check(toc.aligned == (kind == "aligned" or kind in LEADER_KINDS), f"kiểu số trang aligned={toc.aligned}")
    if kind in LEADER_KINDS:
        check(
            all(e.leader for e in toc.entries) and not any("." * 3 in e.title or ". ." in e.title for e in toc.entries),
            "mọi mục có chấm dẫn tách khỏi tên mục",
        )
    if kind == "wrapped":
        check(any(len(e.lines) == 2 for e in toc.entries), "mục xuống dòng được ghép thành một mục hai dòng")
    check(translate_page(toc, fake_state(), None, "SYSTEM"), "dịch tên mục qua request JSON")
    check(toc.texts.get("h0") == "Mục lục", "tiêu đề dịch đúng")
    if kind == "merged":
        check(toc.texts.get("e0") == "1 Giới thiệu", "số chương dính trong ô tên được giữ lại sau khi dịch")
    work = build_pages(src, [toc])
    page = work[0]
    ws = words(page)
    check(all(0 <= w[0] and w[2] <= page.rect.width and 0 <= w[1] and w[3] <= page.rect.height for w in ws), "mọi chữ nằm trong trang")
    check(
        not any(a is not b and abs(a[1] - b[1]) < 3 and a[0] < b[2] - 0.5 and b[0] < a[2] - 0.5 for a in ws for b in ws),
        "không có hai từ đè lên nhau",
    )
    text = page.get_text()
    check("Giới thiệu" in text and "Introduction" not in text, "tên mục đã là tiếng Việt, không còn tiếng Anh")
    for e in toc.entries:  # section numbers stay in place, page numbers stand after the titles and do not overlap them
        if e.number is not None:
            hit = [w for w in ws if abs(w[0] - e.number.x0) < 0.6 and abs(w[3] - e.number.y1) < 3 and w[4] == e.number.text.strip()]
            if not hit:
                check(False, f"số mục {e.number.text} giữ nguyên chỗ")
                return
    check(True, "số mục giữ nguyên chỗ")
    pages_ok = True
    for e in toc.entries:
        near = [w for w in ws if w[4] == e.page.text.strip() and w[1] - 3 < e.lines[-1].y1 + 14 and w[3] > e.lines[0].y0 - 4]
        pages_ok &= bool(near)
    check(pages_ok, "mỗi số trang vẫn nằm cạnh mục của nó")
    if kind in LEADER_KINDS:
        text_now = page.get_text()
        dots = [d["rect"] for d in page.get_drawings() if d.get("fill") is not None and d.get("items")]
        check(len(dots) == len(toc.entries) and ". ." not in text_now, "mỗi mục có một hàng chấm tròn vẽ lại, không còn chữ chấm")
        check(not any(d.get("dashes") not in (None, "", "[] 0") for d in page.get_drawings()), "không còn nét đứt gốc")
        ok = True
        for e in toc.entries:
            title_end = max(
                (
                    w[2]
                    for w in ws
                    if abs(w[3] - e.lines[0].y1) < 3 and w[0] > e.lines[0].x0 - 1 and w[2] < 495 and w[4] != e.page.text.strip()
                ),
                default=0,
            )
            row_dots = [r for r in dots if e.page.y0 - 1 < r.y1 < e.page.y1 + 1]
            page_x0 = min((w[0] for w in ws if w[4] == e.page.text.strip() and w[0] > 300 and abs(w[3] - e.page.y1) < 3), default=1e9)
            ok &= bool(row_dots) and min(r.x0 for r in row_dots) > title_end - 0.5 and max(r.x1 for r in row_dots) < page_x0 + 0.5
        check(ok, "chấm dẫn nằm giữa tên mục và số trang trên mọi dòng")
    if kind in ("aligned",) + LEADER_KINDS:
        rights = {round(w[2]) for e in toc.entries for w in ws if w[4] == e.page.text.strip() and abs(w[3] - e.page.y1) < 40}
        check(any(abs(r - 500) <= 1 for r in rights), "số trang vẫn canh lề phải")
    with tempfile.TemporaryDirectory() as tmp:
        mono = Path(tmp, "x.vi.mono.pdf")
        base = pymupdf.open()  # fake output PDF: 3 pages, page 1 is the contents page
        for _ in range(3):
            base.new_page(width=576, height=648).insert_text((60, 100), "English body", fontname="tiro", fontsize=10)
        base.save(str(mono))
        apply_to_mono(mono, work, [toc])
        m = pymupdf.open(str(mono))
        check(
            len(m) == 3 and "Giới thiệu" in m[0].get_text() and "English body" in m[1].get_text(),
            "thay đúng trang mục lục, giữ các trang khác",
        )
    keep = os.environ.get("TOC_CHECK_KEEP")
    if keep:
        out = Path(keep)
        out.mkdir(parents=True, exist_ok=True)
        page.get_pixmap(dpi=100).save(str(out / f"{kind}.png"))


def test_overflow(check) -> None:
    print("tên mục dài quá chỗ trống")
    src = build_source("aligned")
    toc = parse_page(src[0], 0)
    translate_page(toc, fake_state(), None, "SYSTEM")
    key = next(k for k, t in toc.keyed() if t == "Applications")
    toc.texts[key] = "Các ứng dụng " + "rất dài " * 40  # cannot fit even when shrunk to 68%
    page = build_pages(src, [toc])[0]
    text = page.get_text()
    ws = page.get_text("words")
    check("Applications" in text and "Giới thiệu" in text, "mục quá dài giữ nguyên tiếng Anh, các mục khác vẫn được dịch")
    check(
        not any(a is not b and abs(a[1] - b[1]) < 3 and a[0] < b[2] - 0.5 and b[0] < a[2] - 0.5 for a in ws for b in ws),
        "không có hai từ đè lên nhau",
    )


def plain_toc(rows, heading=None, two_col=False, links=False, italic_all=False) -> pymupdf.Document:
    """Simple contents: number, title, page number right after the title. two_col: first half in the left column, rest in the right."""
    doc = pymupdf.open()
    for _ in range(4 if links else 1):  # with links, add target pages far from the contents page, like a real contents page
        doc.new_page(width=576, height=648)
    page = doc[0]
    if heading:
        page.insert_text((60, 100), heading, fontname="tiit", fontsize=20)
    half = (len(rows) + 1) // 2
    for i, (num, title, pg) in enumerate(rows):
        col, row = (i // half, i % half) if two_col else (0, i)
        x, y = 60 + 270 * col, 160 + 15 * row
        font = "tiit" if italic_all else "tiro"
        page.insert_text((x, y), num, fontname="tiro", fontsize=10)
        page.insert_text((x + 25, y), title, fontname=font, fontsize=10)
        w = pymupdf.get_text_length(title, fontname=font, fontsize=10)
        page.insert_text((x + 25 + w + 14, y), pg, fontname="tiro", fontsize=10)
        if links:
            page.insert_link(
                {"kind": pymupdf.LINK_GOTO, "from": pymupdf.Rect(x, y - 9, x + 25 + w + 25, y + 2), "page": 2, "to": pymupdf.Point(0, 0)}
            )  # points to a far page, like a real contents page
    return doc


def vi_state(mapping):
    def complete(messages, **_):
        items = json.loads(messages[0]["content"].split("## Here is the input:", 1)[1])
        return json.dumps([{"id": it["id"], "output": mapping.get(it["input"], it["input"])} for it in items], ensure_ascii=False), {}

    return ProxyState(SimpleNamespace(complete=complete, model="fake"), review=False)


def test_edge_cases(check, tmp_path: Path) -> None:
    from twinlex.tocpage.detect import Cell, Entry, _style  # noqa: E402

    rows = [
        (str(i + 1), name, str(3 + 4 * i))
        for i, name in enumerate(["Foundations", "Methods", "Gradients", "Descent", "Momentum", "Constraints", "Duality", "Algorithms"])
    ]
    mapping = {
        "Foundations": "Nền tảng",
        "Methods": "Phương pháp",
        "Gradients": "Gradient",
        "Descent": "Xuống dốc",
        "Momentum": "Động lượng",
        "Constraints": "Ràng buộc",
        "Duality": "Đối ngẫu",
        "Algorithms": "Thuật toán",
    }

    print("ký hiệu mà font Noto không vẽ được")
    src = plain_toc(rows, "Contents")
    toc = parse_page(src[0], 0)
    translate_page(toc, vi_state({**mapping, "Methods": "Gradient ∇f và ∂f"}), None, "S")
    text = build_pages(src, [toc])[0].get_text()
    check("Methods" in text and "∇" not in text and "Nền tảng" in text, "mục có ∇ ∂ giữ tiếng Anh, các mục khác vẫn được dịch")

    print("liên kết bấm được")
    src = plain_toc(rows, "Contents", links=True)
    toc = parse_page(src[0], 0)
    translate_page(toc, vi_state(mapping), None, "S")
    work = build_pages(src, [toc])
    with tempfile.TemporaryDirectory() as tmp:
        mono = Path(tmp, "x.vi.mono.pdf")
        d = pymupdf.open()
        for _ in range(4):
            d.new_page(width=576, height=648)
        d.save(str(mono))
        apply_to_mono(mono, work, [toc])
        check(len(pymupdf.open(str(mono))[0].get_links()) == len(rows), "giữ đủ liên kết")

    print("trang ngắn")
    short = plain_toc(rows[:3], "Contents")
    check(parse_page(short[0], 0) is not None, "3 mục có tiêu đề Contents thì nhận ra")
    check(parse_page(plain_toc(rows[:3])[0], 0) is None, "3 mục không có tiêu đề thì không nhận (tránh nhầm)")
    book = pymupdf.open()
    book.insert_pdf(plain_toc(rows * 2, "Contents"))
    book.insert_pdf(plain_toc([(str(i), f"Tail {i}", str(60 + 3 * i)) for i in range(1, 4)]))
    tmp_pdf = tmp_path / "toc-check-book.pdf"
    book.save(str(tmp_pdf))
    check([t.index for t in find_toc_pages(tmp_pdf)] == [0, 1], "trang cuối 3 mục sát một trang mục lục thì nhận ra")
    tmp_pdf.unlink(missing_ok=True)

    print("hai cột")
    two = plain_toc(rows * 2, "Contents", two_col=True)
    toc = parse_page(two[0], 0)
    check(toc is not None and len(toc.entries) == 16, "mục lục hai cột nhận ra đủ 16 mục")
    if toc:
        longer = {k: v + " rất dài thêm nữa để thử cột" for k, v in mapping.items()}
        translate_page(toc, vi_state(longer), None, "S")
        page = build_pages(two, [toc])[0]
        ws = page.get_text("words")
        left_words = [w for w in ws if w[0] < 320 and w[1] > 150]
        check(all(w[2] <= 330 for w in left_words), "chữ cột trái không tràn sang cột phải")
        check(
            not any(a is not b and abs(a[1] - b[1]) < 3 and a[0] < b[2] - 0.5 and b[0] < a[2] - 0.5 for a in ws for b in ws),
            "hai cột không có chữ đè nhau",
        )

    print("chữ đầu trang canh lề phải")
    rt = plain_toc(rows, "Contents")
    rp = rt[0]
    rp.insert_text((475, 46), "contents", fontname="tiro", fontsize=10)  # odd-page header: flush right, then the page number
    rp.insert_text((532, 46), "ix", fontname="tiro", fontsize=10)
    toc = parse_page(rt[0], 0)
    translate_page(toc, vi_state({**mapping, "contents": "mục lục của sách"}), None, "S")
    pg = build_pages(rt, [toc])[0]
    hw = [w for w in pg.get_text("words") if w[1] < 60 and w[0] > 300 and w[4] not in ("ix",)]
    check(
        bool(hw) and max(w[2] for w in hw) <= 523 and min(w[0] for w in hw) > 400,
        "chữ đầu trang canh phải vẫn dừng đúng mép phải, không đè số trang",
    )

    print("số trang phụ lục")
    app = plain_toc(
        [
            ("A.1", "Proofs", "A-1"),
            ("A.2", "Tables", "A-3"),
            ("A.3", "Notes", "A-7"),
            ("B.1", "Data", "B-1"),
            ("B.2", "Code", "B-4"),
            ("B.3", "Misc", "B-9"),
        ],
        "Contents",
    )
    check(parse_page(app[0], 0) is not None, "số trang kiểu A-1, B-4 nhận ra")
    check(
        parse_page(plain_toc([(str(i), f"Part {i}", str(p)) for i, p in enumerate([5, 12, 3, 9, 1, 20, 2, 18], 1)])[0], 0) is None,
        "số trang lộn xộn (giống bảng số liệu) vẫn không bị nhận",
    )

    print("kiểu chữ và nối dòng")
    check(
        _style({"flags": 0, "font": "MyriadPro-Regular", "color": 0})[0] is False
        and _style({"flags": 4, "font": "X", "color": 0})[0] is True,
        "font không báo serif được coi là sans, có cờ serif là serif",
    )

    def c(t):
        return Cell(t, 0, 1, 0, 1, 1, 10, True, False, False, (0, 0, 0))

    check(
        Entry(None, [c("A state-of-the-"), c("art survey")], c("5")).title == "A state-of-the-art survey",
        "dòng kết thúc bằng gạch nối trong từ ghép được nối liền",
    )
    check(
        Entry(None, [c("Gradient"), c("descent methods")], c("5")).title == "Gradient descent methods",
        "dòng thường vẫn nối bằng khoảng trắng",
    )
    mix = pymupdf.open()
    mp = mix.new_page(width=576, height=648)
    for i in range(7):
        y = 160 + 15 * i
        mp.insert_text((60, y), str(i + 1), fontname="tiro", fontsize=10)
        mp.insert_text((85, y), "The ", fontname="tiit", fontsize=10)
        w0 = pymupdf.get_text_length("The ", fontname="tiit", fontsize=10)
        mp.insert_text((85 + w0, y), "norm", fontname="tiit", fontsize=10)
        w1 = w0 + pymupdf.get_text_length("norm", fontname="tiit", fontsize=10)
        mp.insert_text((85 + w1, y), "s", fontname="tiro", fontsize=10)
        mp.insert_text((85 + w1 + 20, y), str(3 + 4 * i), fontname="tiro", fontsize=10)
    mt = parse_page(mix[0], 0)
    check(
        mt is not None and all(e.lines[0].italic for e in mt.entries),
        "tên mục nghiêng gần hết thì giữ kiểu nghiêng (kiểu của đoạn dài nhất)",
    )


def _goto_targets(page) -> list[int]:
    return sorted(link["page"] for link in page.get_links() if link["kind"] == pymupdf.LINK_GOTO)


def test_targets_of_contents_page_survive(check, tmp_path: Path) -> None:
    """Outline entries and links on other pages that point at the contents page stay after it is redrawn; the contents page's own
    links keep their targets."""
    rows = [(str(i + 1), name, str(3 + 4 * i)) for i, name in enumerate(["Foundations", "Methods", "Gradients", "Descent", "Momentum"])]
    mapping = {
        "Foundations": "Nền tảng",
        "Methods": "Phương pháp",
        "Gradients": "Gradient",
        "Descent": "Xuống dốc",
        "Momentum": "Động lượng",
    }
    src = pymupdf.open()  # cover, contents page (index 1, links to page 3), two more pages
    src.new_page(width=576, height=648).insert_text((60, 100), "Cover page", fontname="tiro", fontsize=10)
    src.insert_pdf(plain_toc(rows, "Contents", links=True))
    toc = parse_page(src[1], 1)
    assert toc is not None
    translate_page(toc, vi_state(mapping), None, "S")
    work = build_pages(src, [toc])
    n = len(src)

    def finish(doc: pymupdf.Document, path: Path, target: int) -> None:
        """Outline entry and a GOTO link on the last page, both pointing at page `target` (0-based)."""
        doc.set_toc([[1, "Cover", 1], [1, "Contents", target + 1]])
        doc[len(doc) - 1].insert_link(
            {"kind": pymupdf.LINK_GOTO, "from": pymupdf.Rect(60, 60, 200, 80), "page": target, "to": pymupdf.Point(0, 0)}
        )
        doc.save(str(path))

    mono = tmp_path / "x.vi.mono.pdf"
    d = pymupdf.open()
    for _ in range(n):
        d.new_page(width=576, height=648).insert_text((60, 100), "Nội dung tiếng Việt", fontname="tiro", fontsize=10)
    finish(d, mono, 1)

    apply_to_mono(mono, work, [toc])
    out = pymupdf.open(str(mono))
    check([entry[:3] for entry in out.get_toc()] == [[1, "Cover", 1], [1, "Contents", 2]], "mục lục điện tử vẫn trỏ tới trang mục lục")
    check(_goto_targets(out[len(out) - 1]) == [1], "liên kết từ trang khác vẫn trỏ tới trang mục lục")
    check(_goto_targets(out[1]) == [3] * len(rows), "liên kết của trang mục lục giữ đúng trang đích")
    check("Nền tảng" in out[1].get_text(), "trang mục lục đã được vẽ lại")


def test_scan(check) -> None:
    print("PDF scan (chữ gốc nằm trong ảnh, vị trí chữ lấy từ lớp OCR)")
    from twinlex.tocpage import retouch_contents

    text_pdf = build_source("ragged")
    toc0 = parse_page(text_pdf[0], 0)
    longest = max(toc0.entries, key=lambda e: e.lines[-1].x1)  # the entry with the longest original text, to test clean erasing
    with tempfile.TemporaryDirectory() as tmp:
        scan = pymupdf.open()
        sp = scan.new_page(width=576, height=648)
        sp.insert_image(sp.rect, pixmap=text_pdf[0].get_pixmap(dpi=200))
        scan_path, ocr_path = Path(tmp, "scan.pdf"), Path(tmp, "scan.ocr.pdf")
        scan.save(str(scan_path))
        text_pdf.save(str(ocr_path))  # fake OCR text layer: same text positions as the image
        mono = Path(tmp, "scan.ocr.vi.mono.pdf")
        d = pymupdf.open()
        d.new_page(width=576, height=648).insert_text((60, 100), "English merged paragraph", fontname="tiro", fontsize=10)
        d.save(str(mono))
        short = {e.title: "Ngắn" for e in toc0.entries} | {"Contents": "Mục lục", "contents": "nội dung"}
        report = retouch_contents(scan_path, [mono], None, vi_state(short), None, "S", lambda *_: None, ocr=ocr_path)
        check(report["pages"] == [1] and report["scanned"], "nhận ra trang mục lục từ lớp chữ OCR")
        m = pymupdf.open(str(mono))
        check(
            "Ngắn" in m[0].get_text() and "Optimization" not in m[0].get_text() and bool(m[0].get_images(full=True)),
            "mono: chữ Việt đã vẽ lại trên nền ảnh scan",
        )
        pix = m[0].get_pixmap(dpi=200)
        import numpy as np

        img = np.frombuffer(pix.samples, np.uint8).reshape(pix.h, pix.w, pix.n)[:, :, :3].mean(axis=2)
        k = 200 / 72
        t = longest.lines[-1]
        band = img[int((t.base - 8) * k) : int((t.base + 2) * k), int((t.x0 + 70) * k) : int((longest.page.x1 + 2) * k)]
        check((band < 160).mean() < 0.003, f"chữ Anh cũ đã bị xóa khỏi ảnh (điểm mực còn lại {(band < 160).mean():.4f})")
    # OCR often misreads section numbers ("3.1" as "3-1", "4.1" as "4a"): still recognized
    ocr_rows = [
        ("3.", "Bracketing", "43"),
        ("3-1", "Unimodality", "43"),
        ("3.2", "Finding Brackets", "44"),
        ("33", "Fibonacci Search", "45"),
        ("3-4", "Golden Section", "47"),
        ("4a", "Descent Directions", "61"),
        ("4.2", "Step Factors", "62"),
        ("43", "Line Search", "64"),
        ("4.4", "Approximate Search", "65"),
        ("4.5", "Trust Regions", "71"),
    ]
    check(parse_page(plain_toc(ocr_rows, "Contents")[0], 0) is not None, "số mục bị OCR đọc sai không làm mất nhận diện")


def test_scan_measure_and_tilt(check) -> None:
    print("PDF scan: đo từ ảnh, nghiêng")
    import numpy as np

    from twinlex.tocpage import scan as scan_mod
    from twinlex.tocpage.render import Fonts

    text_pdf = build_source("ragged")
    toc = parse_page(text_pdf[0], 0)
    for e in toc.entries:  # the OCR layer measures size and style wrongly: assign junk to prove the final value is measured from the image
        for c in [*e.lines, e.page]:
            c.size, c.italic = 6.0, False
    sc = pymupdf.open()
    sp = sc.new_page(width=576, height=648)
    sp.insert_image(sp.rect, pixmap=text_pdf[0].get_pixmap(dpi=300))
    scan_mod.measure(sc[0], toc, Fonts())
    chapters = [e for e in toc.entries if e.number is not None and "." not in e.number.text]
    sections = [e for e in toc.entries if e.number is not None and "." in e.number.text]
    check(chapters and all(e.lines[0].italic for e in chapters), "tên chương (chữ nghiêng trong ảnh) được nhận là nghiêng")
    check(sections and not any(e.lines[0].italic for e in sections), "tên mục con (chữ đứng) không bị nhận là nghiêng")
    numbered = [
        e for e in toc.entries if e.number is not None
    ]  # Noto is wider than Times, so the width-fitted size is a few tens of percent smaller than the real size
    check(
        all(0.75 < e.lines[0].size / (10 if e in chapters else 9) < 1.1 for e in numbered)
        and len({e.lines[0].size for e in sections}) == 1,
        "cỡ chữ đo từ bề rộng mực (không phải 6,0 của OCR giả) và đồng đều trong cùng cấp",
    )
    import cv2

    from twinlex.ocr import ocr_pdf
    from twinlex.tocpage import retouch_contents

    pix = text_pdf[0].get_pixmap(dpi=300)
    img = np.frombuffer(pix.samples, np.uint8).reshape(pix.h, pix.w, 3)
    h, w = img.shape[:2]
    tilt = cv2.warpAffine(
        img, cv2.getRotationMatrix2D((w / 2, h / 2), 1.0, 1.0), (w, h), borderValue=(255, 255, 255), flags=cv2.INTER_CUBIC
    )
    ok, jpg = cv2.imencode(".jpg", cv2.cvtColor(tilt, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 80])
    with tempfile.TemporaryDirectory() as tmp:
        scan_path, ocr_path = Path(tmp, "tilt.pdf"), Path(tmp, "tilt.ocr.pdf")
        d = pymupdf.open()
        q = d.new_page(width=576, height=648)
        q.insert_image(q.rect, stream=jpg.tobytes())
        d.save(str(scan_path))
        ocr_pdf(scan_path, ocr_path)
        ocr_dirs = [
            math.atan2(ln["dir"][1], ln["dir"][0])
            for b in pymupdf.open(str(ocr_path))[0].get_text("dict")["blocks"]
            if b["type"] == 0
            for ln in b["lines"]
        ]
        print(f"    góc lớp chữ sau xoay thẳng: lớn nhất {math.degrees(max(map(abs, ocr_dirs))):.2f} độ")
        # --deskew with RapidOCR: without it the text layer is skewed by a full 1 degree
        residual = math.radians(0.15)
        check(
            len(ocr_dirs) >= 8 and all(abs(a) < residual for a in ocr_dirs),
            "OCR xoay thẳng scan nghiêng 1 độ: lớp chữ gần ngang (chữ nghiêng bị BabelDOC bỏ qua, cả trang không được dịch)",
        )
        found = find_toc_pages(ocr_path, deskew=True)
        print(f"    góc khung trang mục lục: {math.degrees(found[0].frame.angle) if found else None}")
        check(
            len(found) == 1 and len(found[0].entries) >= 8 and abs(found[0].frame.angle) < residual,
            "scan nghiêng 1 độ vẫn nhận ra trang mục lục, góc còn lại nhỏ sau khi xoay thẳng",
        )
        mono = Path(tmp, "tilt.ocr.vi.mono.pdf")
        m = pymupdf.open()
        m.new_page(width=576, height=648)
        m.save(str(mono))
        names = {e.title: "Ngắn" for e in found[0].entries}
        # like the pipeline: the page is built from the OCRed PDF (image already straightened), not from the original scan
        report = retouch_contents(
            ocr_path,
            [mono],
            None,
            vi_state(names | {"Contents": "Mục lục", "contents": "nội dung"}),
            None,
            "S",
            lambda *_: None,
            ocr=ocr_path,
        )
        check(report["pages"] == [1], "dựng lại được trang scan nghiêng")
        out = pymupdf.open(str(mono))[0]
        dirs = [
            ln["dir"]
            for b in out.get_text("dict")["blocks"]
            if b["type"] == 0
            for ln in b["lines"]
            if "Ngắn" in "".join(sp["text"] for sp in ln["spans"])
        ]
        check(
            bool(dirs) and all(abs(math.atan2(d[1], d[0]) - found[0].frame.angle) < 0.004 for d in dirs),
            "chữ Việt vẽ lại thẳng hàng với dòng chữ của trang đã xoay thẳng",
        )
        left = out.get_text()
        check(
            bool(out.get_images(full=True)) and not any(e.title in left for e in found[0].entries if len(e.title) > 3),
            "trang vẽ lại giữ ảnh scan và không còn lớp chữ OCR tiếng Anh ẩn",
        )


def test_parallel_pages(check) -> None:
    """Several contents pages translated in parallel give the right result and the same requests as translating them one page at a time."""
    import threading
    import time

    from twinlex.llm import LLMError
    from twinlex.resume import ResumeStore
    from twinlex.tocpage.translate import translate_pages

    print("nhiều trang mục lục song song")
    page_names = [
        ["Contents", "1 Introduction", "1.1 Exercises"],
        ["2 Methods", "2.1 Exercises", "Summary"],
        ["3 Results", "3.1 Exercises"],
        ["4 Notes", "Summary"],
    ]

    def pages():
        return [SimpleNamespace(keyed=lambda names=names: [(f"e{i}", n) for i, n in enumerate(names)], texts={}) for names in page_names]

    def state(resume: bool, tmp: str, fail_on: str | None = None, delay: float = 0.0):
        calls: list[list[str]] = []
        live = {"now": 0, "max": 0}
        lock = threading.Lock()

        def complete(messages, **_):
            items = json.loads(messages[0]["content"].split("## Here is the input:", 1)[1])
            with lock:
                calls.append([it["input"] for it in items])
                live["now"] += 1
                live["max"] = max(live["max"], live["now"])
            try:
                time.sleep(delay)
                if fail_on and any(it["input"] == fail_on for it in items):
                    raise LLMError("lỗi giả")
                return json.dumps([{"id": it["id"], "output": "vi " + it["input"]} for it in items], ensure_ascii=False), {}
            finally:
                with lock:
                    live["now"] -= 1

        store = None
        if resume:
            store = ResumeStore(Path(tmp), {"test": 1})
            store.open(fresh=True)
        return ProxyState(SimpleNamespace(complete=complete, model="fake"), review=False, resume=store), calls, live

    with tempfile.TemporaryDirectory() as tmp:
        Path(tmp, "a").mkdir()
        serial_state, serial_calls, _ = state(True, str(Path(tmp, "a")))
        serial = pages()
        serial_ok = [translate_pages([t], serial_state, None, "S")[0] for t in serial]
        Path(tmp, "b").mkdir()
        par_state, par_calls, live = state(True, str(Path(tmp, "b")), delay=0.3)
        par = pages()
        started = time.monotonic()
        par_ok = translate_pages(par, par_state, None, "S", workers=4)
        wall = time.monotonic() - started
        check(par_ok == serial_ok == [True] * 4, "mọi trang dịch được")
        check([t.texts for t in par] == [t.texts for t in serial], "bản dịch giống hệt khi dịch lần lượt")
        check(
            sorted(map(sorted, par_calls)) == sorted(map(sorted, serial_calls)),
            f"cùng các request như khi dịch lần lượt ({len(par_calls)} request)",
        )
        check(par_state.stats == serial_state.stats, "cùng bộ đếm của proxy")
        check(
            sum(c.count("Exercises") for c in par_calls) == 1 and sum(c.count("Summary") for c in par_calls) == 1,
            "tên mục lặp ở nhiều trang chỉ gửi một lần",
        )
        check(
            live["max"] > 1 and wall < 0.3 * len(par_calls) * 0.75,
            f"các request chạy song song (cùng lúc tối đa {live['max']}, {wall:.2f} s)",
        )
        Path(tmp, "c").mkdir()
        fail_state, fail_calls, _ = state(True, str(Path(tmp, "c")), fail_on="Contents")
        failed = pages()
        fail_ok = translate_pages(failed, fail_state, None, "S", workers=4)
        check(fail_ok == [False, True, True, True], "trang lỗi giữ bản BabelDOC, trang khác vẫn dịch được")
        check(
            failed[1].texts.get("e1") == "2.1 vi Exercises" and ["Exercises"] in fail_calls,
            "tên mục của trang lỗi được trang sau gửi riêng",
        )
        plain_state, plain_calls, _ = state(False, tmp)
        plain = pages()
        translate_pages(plain, plain_state, None, "S", workers=4)
        check(
            sum(c.count("Exercises") for c in plain_calls) == 3,
            "không có phần dở dang (không tra lại được) thì mỗi trang tự gửi tên của mình, như khi dịch lần lượt",
        )


JA_TOC = TEST_FIXTURES / "ja" / "digital-guidebook-toc.json"
JA_SHA = "4e374786cb30ac3b25cf0c476b2e5c81b21fba3c062fbdf9661a7bb2bd19a8a2"


def build_ja_page(lines: list[str]) -> pymupdf.Document:
    """目次 page built from the lines of a real text layer (packages/core/tests/fixtures/ja): full-width section numbers, leader dots,
    wrapped entries returning to the left margin."""
    import re

    doc = pymupdf.open()
    page = doc.new_page(width=595, height=842)
    y = 110.0
    for line in lines:
        m = re.match(r"^(.*?)\s*\.{3,}\s*(\d+)$", line)
        text, number = (m.group(1), m.group(2)) if m else (line, None)
        level = (
            1
            if re.match(r"^[０-９]+ ", text) or text.strip() == "目次"
            else 2
            if re.match(r"^[０-９]+\.[０-９]+", text)
            else 3
            if re.match(r"^\d+\)", text)
            else 1
        )
        x = 97.0 + 12 * (level - 1)
        if page.rect.height - y < 60:
            break
        page.insert_text((x, y), text, fontname="japan", fontsize=12)
        if number is not None:
            width = pymupdf.get_text_length(text, fontname="japan", fontsize=12)
            page.insert_text((x + width + 6, y), "." * max(3, int((503 - x - width - 12) / 4.2)), fontname="helv", fontsize=12)
            page.insert_text((503.9, y), number, fontname="helv", fontsize=12)
        y += 18
    return doc


def test_japanese(check) -> None:
    print("trang 目次 tiếng Nhật")
    data = json.loads(JA_TOC.read_text(encoding="utf-8"))
    check(bool(data.get("source")) and "PDL" in data.get("license", ""), "fixture ghi nguồn và giấy phép PDL1.0")
    page4 = data["pages"][0]["lines"]
    doc = build_ja_page(page4)
    toc = parse_page(doc[0], 0)
    check(toc is not None, "trang 目次 dựng từ fixture được nhận ra")
    if toc is None:
        return
    titles = {e.title: e.page.text for e in toc.entries}
    check(
        titles.get("１ はじめに") == "4" and titles.get("１.１ 目的とスコープ") == "4",
        "mục số toàn chiều rộng (１, １.１) và số trang đúng",
    )
    wrapped = next((t for t in titles if t.startswith("２.１ テキスト生成AI") and t.endswith("を用いるリスク")), None)
    check(
        wrapped is not None and titles[wrapped] == "8",
        f"mục xuống dòng (quay về lề trái) ghép thành một mục không thêm dấu cách ({wrapped!r})",
    )
    check(sum(1 for e in toc.entries if len(e.lines) > 1) >= 4, "các mục xuống dòng khác cũng được ghép")
    check(any(t.startswith("1) 情報検索サービス") for t in titles), "mục cấp 3 kiểu '1)' giữ nguyên")
    check(
        [h.title for h in toc.headings] == ["目次"], f"tiêu đề 目次 là heading, không dính vào mục đầu ({[h.title for h in toc.headings]})"
    )
    check(all(e.title != "目次目次" for e in toc.entries), "dòng 目次 không bị ghép đôi")
    from twinlex.tocpage.render import Fonts, plan_entry
    from twinlex.tocpage.translate import _prepare, split_prefix

    _, prefixes = _prepare(toc)
    check(
        "1.1 " in prefixes.values() and not any(c in "０１２３４５６７８９" for v in prefixes.values() for c in v),
        "số mục toàn chiều rộng đổi sang chữ số thường (Noto không vẽ được １.１)",
    )
    check(
        toc.right_limit >= max(e.page.x1 for e in toc.entries),
        f"mép phải không hẹp hơn số trang thật ({toc.right_limit:.1f} so với {max(e.page.x1 for e in toc.entries):.1f}): mục lục Word của "
        f"Nhật có số trang ngoài lề đối xứng",
    )
    fonts = Fonts()
    drawn = [plan_entry(e, "1.1 Mục đích và phạm vi của tài liệu", toc, fonts) for e in toc.entries[:6]]
    check(all(drawn), "mục dài hơn số trang thật vẫn được vẽ lại (Noto rộng hơn font gốc một chút)")
    check(
        split_prefix("１.１ 目的とスコープ") == ("１.１ ", "目的とスコープ")
        and split_prefix("第3章 まとめ") == ("第3章 ", "まとめ")
        and split_prefix("2.1 Intro") == ("2.1 ", "Intro"),
        "split_prefix nhận số mục toàn chiều rộng và 第N章",
    )
    from twinlex.tocpage.detect import NUMBER_RE, PAGE_RE, TITLE_RE, clean_page

    check(
        all(TITLE_RE.search(t) for t in ("目次", "図目次", "表目次", "目 次", "Contents", "List of Figures")),
        "TITLE_RE nhận 目次, 図目次, 表目次, '目 次'",
    )
    check(
        NUMBER_RE.match("第3章") is not None and PAGE_RE.match(clean_page("２６")) is not None and clean_page("２６") == "26",
        "số trang toàn chiều rộng chuẩn hóa NFKC",
    )


@pytest.mark.samples
def test_japanese_guidebook(check, sample) -> None:
    print("trang 目次 tiếng Nhật: sách hướng dẫn thật")
    guidebook = sample("ja/digital-guidebook.pdf", JA_SHA)
    hits = [t.index + 1 for t in find_toc_pages(guidebook, list(range(10)))]
    check(hits == [4, 5, 6], f"sách hướng dẫn thật: nhận ra các trang 目次 4–6 ({hits})")
    pages = find_toc_pages(guidebook, [4, 5])
    check(
        len(pages[0].entries) >= 30 and pages[0].entries[0].title == "４.５ ４章 まとめ" and pages[0].entries[0].page.text == "26",
        "trang 5: mục đầu '４.５ ４章 まとめ' trang 26",
    )


def _tight_toc(rows, top: float = 160, heading: str | None = None, chapters=(), running: str | None = None) -> pymupdf.Document:
    """Contents like the BABOK guide: page number 0.83 em after the title (closer than MERGE_GAP), "®" raised as a superscript
    inside a title (written as "BABOK^"), first row at `top`, chapter headings without page numbers before the given rows,
    optional running head at the top of the page."""
    doc = pymupdf.open()
    page = doc.new_page(width=576, height=648)
    if running:
        page.insert_text((60, 30), running, fontname="tiro", fontsize=8)
    if heading:
        page.insert_text((60, top - 30), heading, fontname="tiit", fontsize=20)
    y = top
    for i, (num, title, pg) in enumerate(rows):
        if i in chapters:
            page.insert_text((60, y), f"Chapter {i + 1}: Part {i + 1}", fontname="tibo", fontsize=12)
            y += 17.5
        page.insert_text((100, y), num, fontname="tiro", fontsize=10)
        x = 140.0
        for k, part in enumerate(title.split("^")):
            if k:
                page.insert_text((x, y - 3), "®", fontname="tiro", fontsize=7)
                x += pymupdf.get_text_length("®", fontname="tiro", fontsize=7)
            page.insert_text((x, y), part, fontname="tiro", fontsize=10)
            x += pymupdf.get_text_length(part, fontname="tiro", fontsize=10)
        page.insert_text((x + 8.3, y), pg, fontname="tiro", fontsize=10)
        y += 17.5
    return doc


def test_tight_layouts(check) -> None:
    print("mục lục số trang sát tên mục, ký hiệu ®, bắt đầu sát mép trên")
    rows = [(f"1.{i}", f"Section number {i}", str(3 * i + 1)) for i in range(1, 9)]
    toc = parse_page(_tight_toc(rows)[0], 0)
    check(toc is not None and len(toc.entries) == 8, "số trang cách tên mục 0.83 em vẫn là cột số trang")
    check(toc is not None and toc.entries[0].page.text.strip() == "4", "số trang không bị gộp vào tên mục")

    sup = [(n, f"The BABOK^ Guide {t[-1]}", p) for n, t, p in rows]
    toc = parse_page(_tight_toc(sup)[0], 0)
    check(toc is not None and len(toc.entries) == 8, "ký hiệu ® nâng lên không làm hỏng dòng")
    check(toc is not None and toc.entries[0].title.startswith("The BABOK®"), "® nằm trong tên mục, đúng vị trí")

    toc = parse_page(_tight_toc(rows, top=40, running="Table of Contents")[0], 0)
    check(toc is not None and len(toc.entries) == 8, "mục đầu trang nằm trong dải mép trên vẫn được giữ")
    stray = _tight_toc(rows, top=160)
    stray[0].insert_text((300, 40), "2.3", fontname="tiro", fontsize=8)
    stray[0].insert_text((330, 40), "Running head", fontname="tiro", fontsize=8)
    stray[0].insert_text((400, 40), "17", fontname="tiro", fontsize=8)
    toc = parse_page(stray[0], 0)
    check(toc is not None and len(toc.entries) == 8, "dòng đầu trang có số mục lệch cột vẫn là running head")

    few = rows[:7]
    titled = _tight_toc(rows, heading="Table of Contents", chapters=(0, 3, 5))
    check(parse_page(titled[0], 0) is not None, "trang có tiêu đề Contents chia mục theo chương vẫn nhận ra")
    check(parse_page(_tight_toc(few, chapters=(0, 2, 4, 6))[0], 0) is None, "không có tiêu đề: nhiều dòng không số trang thì không nhận")


def test_not_toc(check) -> None:
    print("trang không phải mục lục")
    check(parse_page(build_prose()[0], 0) is None, "trang văn xuôi không bị nhận nhầm")
    check(parse_page(build_table()[0], 0) is None, "trang bảng số liệu không bị nhận nhầm")


def test_real_pdf(check) -> None:
    """Diagnostics on a real PDF chosen by the person running it, replacing the old script's command-line arguments."""
    pdf = os.environ.get("TOC_CHECK_PDF")
    if not pdf:
        pytest.skip("chỉ chạy khi đặt TOC_CHECK_PDF")
    path = Path(pdf)
    hits = [t.index + 1 for t in find_toc_pages(path)]
    print(f"{path.name}: trang mục lục nhận ra = {hits}")
    pages = os.environ.get("TOC_CHECK_PAGES")
    if pages:
        want = [int(p) for p in pages.split(",")]
        check(all(p in hits for p in want), f"các trang {want} có trong danh sách nhận ra")
