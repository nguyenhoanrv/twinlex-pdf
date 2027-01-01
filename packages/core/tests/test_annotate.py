"""Test `twinlex annotate` (packages/core/src/twinlex/annotate.py) on self-built PDFs, no network needed.

  uv run pytest -q packages/core/tests/test_annotate.py

A highlight on the side it was drawn on follows the saved rectangle; a highlight on the other side and a "needs review" highlight become
the whole paragraph; a note becomes the annotation content; the highlight color (notes.json version 2) becomes an annotation color with the
exact RGB of the hl-* token; other versions are rejected; rotated pages; malformed entries, missing or unknown colors, pages outside the
document, and paragraphs absent from the map are skipped with a reason; a broken notes file; bad arguments; atomic write.
"""

import json
import subprocess
from pathlib import Path

import pymupdf

from support.paths import CLI, CORE
from twinlex.annotate import AnnotateError, annotate


def make_pdf(path: Path, rotate: int = 0) -> None:
    doc = pymupdf.open()
    for n in range(2):
        page = doc.new_page(width=600, height=800)
        page.insert_text((60, 100), f"HELLO page {n + 1}", fontsize=14)
        page.insert_text((60, 300), "SECOND paragraph text", fontsize=14)
    if rotate:
        doc[0].set_rotation(rotate)
    doc.save(str(path))


def norm_box(page: pymupdf.Page, rect: pymupdf.Rect) -> list[float]:
    return [rect.x0 / page.rect.width, rect.y0 / page.rect.height, rect.x1 / page.rect.width, rect.y1 / page.rect.height]


def annots(path: Path, page_no: int) -> list:
    with pymupdf.open(str(path)) as doc:
        page = doc[page_no - 1]  # keep a reference to the page while its annotations are in use
        out = []
        for a in page.annots():
            xs, ys = [v[0] for v in a.vertices], [v[1] for v in a.vertices]  # the real bounds of the quads (a.rect adds a margin)
            out.append(
                (
                    a.type[1],
                    a.info.get("content", ""),
                    (min(xs), min(ys), max(xs), max(ys)),
                    a.info.get("title", ""),
                    tuple(round(c * 255) for c in a.colors["stroke"]),
                )
            )
        return out


def cli(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run([*CLI, "annotate", *args], capture_output=True, text=True, cwd=CORE)


def test_annotate(check, tmp_path):
    tmp = tmp_path
    pdf = tmp / "doc.pdf"
    make_pdf(pdf)
    with pymupdf.open(str(pdf)) as d:
        hello = d[0].search_for("HELLO")[0]
        second = d[0].search_for("SECOND paragraph text")[0]
        hello_n, second_n = norm_box(d[0], hello), norm_box(d[0], second)
    pm = {
        "version": 1,
        "paragraphs": [
            {"id": "p1-01-a", "page": 1, "src_box": [0.05, 0.1, 0.9, 0.2], "dst_boxes": [[0.06, 0.11, 0.8, 0.19], [0.06, 0.2, 0.8, 0.25]]},
            {"id": "p1-02-b", "page": 1, "src_box": second_n, "dst_boxes": [second_n]},
            {"id": "p2-01-c", "page": 2, "src_box": [0.1, 0.1, 0.5, 0.2], "dst_boxes": []},
        ],
    }
    (tmp / "paragraphs.json").write_text(json.dumps(pm), encoding="utf-8")
    notes = {
        "version": 2,
        "highlights": [
            {
                "id": "h1",
                "color": "yellow",
                "paragraph_id": "p1-01-a",
                "side": "src",
                "page": 1,
                "rects": [hello_n, [0.1, 0.5, 0.3, 0.52]],
                "text": "HELLO",
                "offset": 0,
                "note": "Ghi chú tiếng Việt: đây là ý chính",
                "created_at": "2026-11-21T10:00:00+07:00",
            },
            {
                "id": "h2",
                "color": "blue",
                "paragraph_id": "p1-01-a",
                "side": "dst",
                "page": 1,
                "rects": [[0.3, 0.3, 0.4, 0.32]],
                "text": "x",
                "offset": 0,
            },
            {
                "id": "h3",
                "color": "red",
                "paragraph_id": "p1-02-b",
                "side": "src",
                "page": 1,
                "rects": [second_n],
                "text": "SECOND",
                "offset": 0,
                "needs_review": True,
                "note": "  ",
            },
            {
                "id": "h4",
                "color": "green",
                "paragraph_id": "p2-01-c",
                "side": "dst",
                "page": 2,
                "rects": [[0.1, 0.1, 0.2, 0.12]],
                "text": "y",
                "offset": 0,
            },
            {
                "id": "h5",
                "color": "yellow",
                "paragraph_id": "p2-01-c",
                "side": "src",
                "page": 2,
                "rects": [[0.1, 0.1, 0.2, 0.12]],
                "text": "z",
                "offset": 0,
                "note": "trang 2",
            },
        ],
    }
    npath = tmp / "notes.json"
    npath.write_text(json.dumps(notes, ensure_ascii=False), encoding="utf-8")

    print("== bên gốc (src)")
    out = tmp / "annotated-src.pdf"
    rep = annotate(pdf, npath, "src", out)
    a1 = annots(out, 1)
    check(rep["annotations"] == 5 and len(rep["skipped"]) == 0, f"5 annotation, không bỏ sót ({rep})")
    check(all(t == "Highlight" for t, *_ in a1) and len(a1) == 3, f"trang 1 có 3 highlight ({len(a1)})")
    h1 = next(a for a in a1 if a[1].startswith("Ghi chú"))
    check(h1[1] == "Ghi chú tiếng Việt: đây là ý chính" and h1[3] == "twinlex", "ghi chú tiếng Việt thành nội dung annotation")
    check(
        abs(h1[2][0] - hello.x0) < 1 and abs(h1[2][1] - hello.y0) < 1,
        f"highlight đầu nằm đúng chỗ chữ HELLO ({h1[2]} so với {tuple(hello)})",
    )
    wide = [a for a in a1 if a[1] == "" and abs(a[2][1] - 0.1 * 800) < 1 and abs(a[2][3] - 0.2 * 800) < 1 and abs(a[2][0] - 0.05 * 600) < 1]
    check(len(wide) == 1, "highlight bên kia (dst) thành cả đoạn theo src_box")
    check(
        any(a[1] == "" and abs(a[2][1] - second.y0) < 3 for a in a1),
        "highlight cần xem lại thành cả đoạn, ghi chú toàn khoảng trắng không thành nội dung",
    )
    check(h1[4] == (255, 205, 0), f"highlight vàng có màu (255, 205, 0) ({h1[4]})")
    check(any(a[4] == (240, 68, 56) and abs(a[2][1] - second.y0) < 3 for a in a1), "highlight đỏ có màu (240, 68, 56)")
    a2 = annots(out, 2)
    check(
        sorted(a[4] for a in a2) == [(52, 168, 83), (255, 205, 0)],
        f"trang 2: highlight xanh lá (52, 168, 83) và vàng ({[a[4] for a in a2]})",
    )
    check(len(a2) == 2 and sorted(a[1] for a in a2) == ["", "trang 2"], f"trang 2 có 2 highlight, một có ghi chú ({len(a2)})")

    print("== bên dịch (dst)")
    out2 = tmp / "annotated-dst.pdf"
    rep = annotate(pdf, npath, "dst", out2)
    b1 = annots(out2, 1)
    check(rep["annotations"] == 5 and len(b1) == 3, "bên dst cũng 5 annotation")
    check(
        any(abs(a[2][0] - 0.3 * 600) < 1 and abs(a[2][1] - 0.3 * 800) < 1 and a[4] == (56, 132, 255) for a in b1),
        "highlight làm ở bên dst dùng hình chữ nhật đã lưu, màu xanh dương (56, 132, 255)",
    )
    multi = [a for a in b1 if abs(a[2][0] - 0.06 * 600) < 1]  # h1 (made on the src side, has a note) maps to the whole dst paragraph
    check(
        len(multi) == 1 and abs(multi[0][2][3] - 0.25 * 800) < 1 and multi[0][1].startswith("Ghi chú"),
        "highlight bên kia thành cả đoạn gồm cả hai dst_boxes (một annotation nhiều quad) và giữ ghi chú",
    )
    a2 = annots(out2, 2)
    check(len(a2) == 2, "trang 2: đoạn không có dst_boxes dùng khung gốc, highlight đúng bên vẫn có")

    print("== trang xoay")
    rpdf = tmp / "rot.pdf"
    make_pdf(rpdf, 90)
    with pymupdf.open(str(rpdf)) as d:
        rot_hello = d[0].search_for("HELLO")[0]  # unrotated coordinates (as PyMuPDF returns them)
        box = norm_box(d[0], rot_hello * d[0].rotation_matrix)  # box in the rotated view frame, as the app sees it
    rn = tmp / "rnotes.json"
    rn.write_text(
        json.dumps(
            {"version": 2, "highlights": [{"id": "r", "color": "yellow", "paragraph_id": "x", "side": "src", "page": 1, "rects": [box]}]}
        ),
        encoding="utf-8",
    )
    ro = tmp / "rot-out.pdf"
    rep = annotate(rpdf, rn, "src", ro)
    with pymupdf.open(str(ro)) as d:
        page = d[0]  # keep a page reference: annotations are unusable once the page has been freed
        ann = next(iter(page.annots()))
        xs, ys = [v[0] for v in ann.vertices], [v[1] for v in ann.vertices]
    got = (min(xs), min(ys), max(xs), max(ys))
    check(
        rep["annotations"] == 1 and all(abs(a - b) < 1 for a, b in zip(got, tuple(rot_hello))),
        f"trang xoay 90 độ: highlight phủ đúng chữ ({got} so với {tuple(rot_hello)})",
    )

    # whole paragraph on a rotated page: the map's paragraph box is the unrotated box (CropBox), the whole-paragraph highlight must cover
    # the text exactly
    with pymupdf.open(str(rpdf)) as d:
        unrot_hello = d[0].search_for("HELLO")[0]
        base = d[0].rect * d[0].derotation_matrix
        pbox = [
            (unrot_hello.x0 - base.x0) / base.width,
            (unrot_hello.y0 - base.y0) / base.height,
            (unrot_hello.x1 - base.x0) / base.width,
            (unrot_hello.y1 - base.y0) / base.height,
        ]
    (tmp / "rot-map").mkdir()
    (tmp / "rot-map" / "paragraphs.json").write_text(
        json.dumps({"version": 1, "paragraphs": [{"id": "pr", "page": 1, "src_box": pbox, "dst_boxes": [pbox]}]}), encoding="utf-8"
    )
    (tmp / "rot-map" / "notes.json").write_text(
        json.dumps(
            {
                "version": 2,
                "highlights": [
                    {"id": "w", "color": "yellow", "paragraph_id": "pr", "side": "dst", "page": 1, "rects": [[0.1, 0.1, 0.2, 0.2]]}
                ],
            }
        ),
        encoding="utf-8",
    )
    rep = annotate(rpdf, tmp / "rot-map" / "notes.json", "src", tmp / "rot-whole.pdf")
    with pymupdf.open(str(tmp / "rot-whole.pdf")) as d:
        page = d[0]
        ann = next(iter(page.annots()))
        xs, ys = [v[0] for v in ann.vertices], [v[1] for v in ann.vertices]
    got = (min(xs), min(ys), max(xs), max(ys))
    check(
        rep["annotations"] == 1 and all(abs(a - b) < 1 for a, b in zip(got, tuple(unrot_hello))),
        f"cả đoạn trên trang xoay 90 độ: khung chưa xoay của bản đồ phủ đúng chữ ({got} so với {tuple(unrot_hello)})",
    )

    print("== mục sai và file sai")
    bad = {
        "version": 2,
        "highlights": [
            "chuỗi",
            {"id": "a", "color": "yellow", "page": 9, "side": "src", "rects": [[0, 0, 1, 1]]},
            {"id": "b", "color": "yellow", "page": 1, "side": "src", "rects": [[0.5, 0.5, 0.4, 0.4]], "paragraph_id": "khong-co"},
            {"id": "c", "color": "yellow", "page": "1", "side": "src", "rects": [[0, 0, 1, 1]]},
            {"id": "d", "color": "yellow", "page": 0, "side": "src", "rects": [[0, 0, 1, 1]]},
            {"id": "e", "color": "yellow", "page": True, "side": "src", "rects": []},
            {"id": "f", "color": "yellow", "page": 1, "side": "src", "rects": [[-1, -1, 2, 2]]},
            {"id": "g", "color": "yellow", "page": 1, "side": "src", "rects": [["x", 0, 1, 1]], "paragraph_id": "p1-01-a"},
            {"id": "h", "color": "yellow", "page": 1, "side": "src", "rects": [[0.1, 0.1, 0.2, 0.2]] * 3, "note": "x" * 5000},
            {"id": "i", "page": 1, "side": "src", "rects": [[0.1, 0.1, 0.2, 0.2]]},
            {"id": "j", "color": "purple", "page": 1, "side": "src", "rects": [[0.1, 0.1, 0.2, 0.2]]},
        ],
    }
    bpath = tmp / "bad.json"
    bpath.write_text(json.dumps(bad), encoding="utf-8")
    out3 = tmp / "bad-out.pdf"
    rep = annotate(pdf, bpath, "src", out3)
    reasons = {s["id"]: s["reason"] for s in rep["skipped"]}
    check(
        rep["annotations"] == 3 and len(rep["skipped"]) == 8,
        f"mục hợp lệ được vẽ, 8 mục sai bị bỏ qua có lý do ({rep['annotations']}, {len(rep['skipped'])})",
    )
    check(
        "trang" in reasons.get("a", "")
        and "không có" in reasons.get("b", "")
        and "trang" in reasons.get("c", "")
        and "trang" in reasons.get("d", "")
        and "trang" in reasons.get("e", ""),
        "lý do nêu trang ngoài tài liệu hoặc thiếu đoạn",
    )
    check(
        "màu" in reasons.get("i", "") and "purple" in reasons.get("j", ""),
        f"highlight thiếu màu hay màu lạ bị bỏ qua có lý do ({reasons.get('i')}, {reasons.get('j')})",
    )
    check(len(annots(out3, 1)) == 3, "khung vượt trang bị cắt về trang, nhiều quad giống nhau vẫn thành annotation")
    empty = tmp / "empty.json"
    empty.write_text(json.dumps({"version": 2, "highlights": []}), encoding="utf-8")
    rep = annotate(pdf, empty, "src", tmp / "empty-out.pdf")
    check(rep == {"annotations": 0, "skipped": []} and (tmp / "empty-out.pdf").is_file(), "không có highlight thì vẫn ghi PDF nguyên bản")
    check(not list(tmp.glob("*.tmp")), "không để lại file tạm")
    for name, content in (
        ("corrupt.json", "{không json"),
        ("list.json", "[]"),
        ("nokey.json", json.dumps({"version": 2})),
        ("v1.json", json.dumps({"version": 1, "highlights": []})),
        ("noversion.json", json.dumps({"highlights": []})),
    ):
        p = tmp / name
        p.write_text(content, encoding="utf-8")
        try:
            annotate(pdf, p, "src", tmp / "x.pdf")
            ok = False
        except AnnotateError:
            ok = True
        check(ok, f"file ghi chú {name} báo AnnotateError")
    try:
        annotate(pdf, npath, "ca-hai", tmp / "x.pdf")
        ok = False
    except AnnotateError:
        ok = True
    check(ok, "--side sai báo lỗi")
    check(not (tmp / "x.pdf").exists(), "lỗi thì không ghi file")
    try:
        annotate(pdf, tmp / "khong-co.json", "src", tmp / "x.pdf")
        ok = False
    except AnnotateError:
        ok = True
    check(ok, "file ghi chú không tồn tại báo lỗi")
    # broken map: a highlight on its own side is still drawn, a highlight on the other side is skipped
    (tmp / "broken-map").mkdir()
    shutil_notes = tmp / "broken-map" / "notes.json"
    shutil_notes.write_text(npath.read_text(encoding="utf-8"), encoding="utf-8")
    (tmp / "broken-map" / "paragraphs.json").write_text("{hỏng", encoding="utf-8")
    rep = annotate(pdf, shutil_notes, "src", tmp / "bm.pdf")
    check(
        rep["annotations"] == 2 and len(rep["skipped"]) == 3,
        f"bản đồ hỏng: chỉ vẽ highlight đúng bên và có rects ({rep['annotations']} vẽ, {len(rep['skipped'])} bỏ)",
    )

    print("== dòng lệnh")
    proc = cli(str(pdf), "--notes", str(npath), "--side", "src", "--out", str(tmp / "cli.pdf"))
    check(
        proc.returncode == 0 and json.loads(proc.stdout)["annotations"] == 5 and (tmp / "cli.pdf").is_file(),
        f"lệnh annotate chạy và in báo cáo JSON ({proc.stdout.strip()[:80]})",
    )
    proc = cli(str(pdf), "--notes", str(tmp / "khong-co.json"), "--side", "src", "--out", str(tmp / "cli2.pdf"))
    check(
        proc.returncode != 0 and "lỗi:" in proc.stderr and not (tmp / "cli2.pdf").exists(),
        "lỗi hiện thông báo tiếng Việt và mã thoát khác 0",
    )
