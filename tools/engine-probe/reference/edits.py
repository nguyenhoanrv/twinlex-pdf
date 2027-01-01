"""The PDF operations of the Python core, next to those of `engine-probe pdf-read` and `pdf-edit`.

edits.py plan FIXTURES FONT OUT      writes OUT/plan.json and the files it names
edits.py check-read SOURCE.pdf READ.json
edits.py check-edit OUT RUST_OUT     repeats every edit with PyMuPDF and pikepdf and compares the pages"""

import json
import math
import sys
from pathlib import Path

import numpy as np
import pikepdf
import pymupdf

TEXT = "Bảng kê yêu cầu: Đặc tả 3 trang, ƯỚC LƯỢNG"
KEEP = {"images": pymupdf.PDF_REDACT_IMAGE_NONE, "graphics": pymupdf.PDF_REDACT_LINE_ART_NONE}
COVERED = {"images": pymupdf.PDF_REDACT_IMAGE_NONE, "graphics": pymupdf.PDF_REDACT_LINE_ART_REMOVE_IF_COVERED}


def plan(fixtures, font, out):
    fixtures, out = Path(fixtures), Path(out)
    out.mkdir(parents=True, exist_ok=True)
    with pymupdf.open(fixtures / "text.pdf") as doc:
        page = doc[0]
        page.insert_link({"kind": pymupdf.LINK_URI, "from": pymupdf.Rect(100, 100, 200, 120), "uri": "https://example.com/a?b=1"})
        page.insert_link({"kind": pymupdf.LINK_GOTO, "from": pymupdf.Rect(100, 130, 200, 150), "page": 1, "to": pymupdf.Point(72, 200)})
        doc.save(out / "source.pdf")
    page = pymupdf.open(out / "source.pdf")[0]
    blocks = sorted(page.get_text("blocks"), key=lambda b: -len(b[4]))
    donor = pymupdf.open(fixtures / "toc.pdf")
    # a page with ruled lines of its own
    lines = pymupdf.open()
    lines.insert_pdf(donor)
    extra = lines.new_page()
    for i in range(6):
        extra.draw_line((80, 100 + 40 * i), (400, 100 + 40 * i), width=1)
        extra.insert_text((90, 125 + 40 * i), f"Row {i} of the table")
    lines.save(out / "donor.pdf")
    picture = pymupdf.Pixmap(pymupdf.csRGB, (0, 0, 120, 60), True)
    picture.set_rect(picture.irect, (30, 120, 200, 128))
    picture.save(out / "picture.png")
    with pikepdf.open(fixtures / "text.pdf") as doc:
        doc.save(out / "locked.pdf", encryption=pikepdf.Encryption(owner="a", user="b"))
    (out / "broken.pdf").write_bytes(b"not a PDF at all\n" * 20)
    answer = {
        "source": str(out / "source.pdf"),
        "donor": str(out / "donor.pdf"),
        "scan": str(fixtures / "scan.pdf"),
        "locked": str(out / "locked.pdf"),
        "broken": str(out / "broken.pdf"),
        "picture": str(out / "picture.png"),
        "font": font,
        "text": TEXT,
        "paragraph": blocks[0][:4],
        "lines_page": len(lines) - 1,
        "lines": [70, 130, 410, 230],
        "point": [150, 700],
        "picture_place": [330, 560, 450, 620],
        "window": [50, 60, 560, 400],
        "quads": [w[:4] for w in page.get_text("words")[30:36]],
    }
    (out / "plan.json").write_text(json.dumps(answer))


def near(a, b, limit=0.01):
    return len(a) == len(b) and all(abs(x - y) <= limit for x, y in zip(a, b))


def check_read(source, read):
    """One line for every way of reading: pages where all of it agrees."""
    doc = pymupdf.open(source)
    pages = json.loads(Path(read).read_text())["pages"]
    agree, counts, first = {}, {}, {}

    def note(name, number, same, count, detail=""):
        agree[name] = agree.get(name, 0) + bool(same)
        counts[name] = counts.get(name, 0) + count
        if not same:
            first.setdefault(name, f"page {number}: {detail}"[:200])

    for number, (page, rust) in enumerate(zip(doc, pages)):
        words = page.get_text("words")
        ours = rust["words"]
        bad = next(((w[:5], o) for w, o in zip(words, ours) if w[4] != o[0] or not near(w[:4], o[1])), (len(words), len(ours)))
        note("words", number, len(words) == len(ours) and bad == (len(words), len(ours)), len(words), bad)
        flags = pymupdf.TEXTFLAGS_WORDS
        raw = [
            (c["c"], *c["origin"], s["size"], s["font"], s["color"])
            for b in page.get_text("rawdict", flags=flags)["blocks"]
            for line in b.get("lines", [])
            for s in line["spans"]
            for c in s["chars"]
        ]
        plain = lambda name: (name or "").split("+")[-1]
        pair = [(a, b) for a, b in zip(raw, rust["chars"]) if a[0] != b[0] or not near(a[1:4], b[1:4]) or plain(a[4]) != plain(b[4]) or a[5] != b[5]]
        note("characters with font, size, colour", number, len(raw) == len(rust["chars"]) and not pair, len(raw), pair[:1] or (len(raw), len(rust["chars"])))
        text = page.get_text(flags=flags)
        note("plain text", number, text.split() == rust["text"].split(), len(text))
        blocks = [b[:4] for b in page.get_text("blocks", flags=flags)]
        note("blocks", number, len(blocks) == len(rust["blocks"]) and all(near(a, b) for a, b in zip(blocks, rust["blocks"])), len(blocks))
        trace = [(c[0], *c[2], s["size"], *s["dir"]) for s in page.get_texttrace() for c in s["chars"]]
        own = []
        for s in rust["trace"]:
            size = math.hypot(*s["dir"])
            own += [(c[0], c[2], c[3], s["size"], s["dir"][0] / size, s["dir"][1] / size) for c in s["chars"]]
        pair = [(a, b) for a, b in zip(trace, own) if a[0] != b[0] or not near(a[1:], b[1:], 0.02)]
        note("texttrace", number, len(trace) == len(own) and not pair, len(trace), pair[:1] or (len(trace), len(own)))
        drawings = [tuple(d["rect"]) for d in page.get_drawings()]
        note("drawings", number, len(drawings) == len(rust["drawings"]) and all(near(a, b["rect"]) for a, b in zip(drawings, rust["drawings"])), len(drawings), (len(drawings), len(rust["drawings"])))
        placed = [i["bbox"] for i in page.get_image_info()]
        note("image places", number, len(placed) == len(rust["placed"]) and all(near(a, b["bbox"]) for a, b in zip(placed, rust["placed"])), len(placed), (len(placed), len(rust["placed"])))
        images = sorted((i[0], i[2], i[3]) for i in page.get_images())
        note("image objects", number, images == sorted(map(tuple, rust["images"])), len(images), (images[:2], rust["images"][:2]))
        links = [tuple(link["from"]) for link in page.get_links()]
        note("links", number, len(links) == len(rust["links"]) and all(near(a, b[0]) for a, b in zip(links, rust["links"])), len(links), (len(links), len(rust["links"])))
        note("page matrix and rotation", number, near(tuple(page.transformation_matrix), rust["ctm"]) and page.rotation == rust["rotation"], 1, (tuple(page.transformation_matrix), rust["ctm"]))
    for name in agree:
        print(f"{name}: {agree[name]} of {len(doc)} pages agree ({counts[name]} items){'; first ' + first[name] if name in first else ''}")


def picture(path, number=0, dpi=100):
    pixmap = pymupdf.open(path)[number].get_pixmap(dpi=dpi)
    return np.frombuffer(pixmap.samples, np.uint8).reshape(pixmap.height, pixmap.width, 3).astype(int)


def check_edit(out, rust):
    out, rust = Path(out), Path(rust)
    plan = json.loads((out / "plan.json").read_text())
    notes = json.loads((rust / "notes.json").read_text())
    point, size = pymupdf.Point(plan["point"]), 14

    def edited(name, work, source="source", number=0):
        doc = pymupdf.open(plan[source])
        work(doc, doc[number])
        doc.save(out / f"{name}.pdf", garbage=3, deflate=True)
        a, b = picture(out / f"{name}.pdf", number), picture(rust / f"{name}.pdf", number)
        before = picture(plan[source], number)
        if a.shape != b.shape:
            return f"different sizes {a.shape} {b.shape}"
        gap = np.abs(a - b).max(axis=2)
        edits = int((np.abs(a - before).max(axis=2) > 0).sum()) if a.shape == before.shape else "all"
        return f"{edits} pixels edited; {int((gap > 0).sum())} differ from PyMuPDF, at most {gap.max()}"

    def text(**options):
        def work(_, page):
            page.insert_font(fontname="Body", fontfile=plan["font"])
            page.insert_text(point, plan["text"], fontname="Body", fontsize=size, **options)

        return work

    def redact(rect, options):
        def work(_, page):
            page.add_redact_annot(pymupdf.Rect(rect), fill=False)
            page.apply_redactions(**options)

        return work

    def swap(doc, page):
        links = [{k: v for k, v in link.items() if k not in ("xref", "id")} for link in page.get_links()]
        doc.insert_pdf(pymupdf.open(plan["donor"]), from_page=0, to_page=0, links=False, annots=False)
        old, new = doc[0].xref, doc[-1].xref
        for key in ("Contents", "Resources", "MediaBox", "CropBox", "Rotate"):
            kind, value = doc.xref_get_key(new, key)
            doc.xref_set_key(old, key, "null" if kind == "null" else value)
        doc.delete_page(len(doc) - 1)
        for link in doc[0].get_links():
            doc[0].delete_link(link)
        for link in links:
            doc[0].insert_link(link)

    def shown(_, page):
        page.show_pdf_page(page.rect, pymupdf.open(plan["donor"]), 0)
        doc, last = page.parent, page.get_contents()[-1]
        x0, y0, x1, y1 = pymupdf.Rect(plan["window"]) * ~page.transformation_matrix
        doc.update_stream(last, f"q {min(x0, x1)} {min(y0, y1)} {abs(x1 - x0)} {abs(y1 - y0)} re W n\n".encode() + doc.xref_stream(last) + b"\nQ")

    def highlight(_, page):
        note = page.add_highlight_annot(quads=[pymupdf.Rect(q).quad for q in plan["quads"]])
        note.set_info(content="Ghi chú thử", title="Twinlex")
        note.update()

    c, s = math.cos(math.radians(25)), math.sin(math.radians(25))
    red, blue = (0.8, 0.1, 0.1), (0.0, 0.2, 0.6)
    results = {
        "redact_text": lambda: edited("redact_text", redact(plan["paragraph"], KEEP)),
        "redact_lines": lambda: edited("redact_lines", redact(plan["lines"], COVERED), "donor", plan["lines_page"]),
        "crate_insert_text": lambda: edited("crate_insert_text", text()),
        "insert_text": lambda: edited("insert_text", text(color=red)),
        "insert_text_turned": lambda: edited("insert_text_turned", text(color=blue, morph=(point, pymupdf.Matrix(c, s, -s, c, 0, 0)))),
        "insert_text_slanted": lambda: edited("insert_text_slanted", text(color=blue, morph=(point, pymupdf.Matrix(1, 0, 0.2, 1, 0, 0)))),
        "insert_text_invisible": lambda: edited("insert_text_invisible", text(render_mode=3)),
        "insert_image": lambda: edited("insert_image", lambda _, page: page.insert_image(pymupdf.Rect(plan["picture_place"]), filename=plan["picture"], keep_proportion=False)),
        "circle": lambda: edited("circle", lambda _, page: page.draw_circle(point, 3, color=None, fill=(0, 0, 0))),
        "swap_page": lambda: edited("swap_page", swap),
        "show_page": lambda: edited("show_page", shown),
        "highlight": lambda: edited("highlight", highlight),
    }
    for name, work in results.items():
        print(f"{name}: {work() if notes[name]['ok'] else 'FAILED ' + notes[name]['error']}")
    for name in ("crate_insert_text", "insert_text", "insert_text_turned", "insert_text_slanted", "insert_text_invisible"):
        page = pymupdf.open(rust / f"{name}.pdf")[0]
        # MuPDF reads slanted or turned words on lines of their own; only the characters have to be there
        joined = "".join(page.get_text().split())
        print(f"{name}: text found again {''.join(plan['text'].split()) in joined}, {notes[name]['note']}")
    wanted = pymupdf.Font(fontfile=plan["font"]).text_length(plan["text"], fontsize=size)
    print(f"text length: {wanted:.4f} / {notes['insert_text']['note']['length']:.4f}")
    annots = [(a.type[1], a.info["content"], a.info["title"], a.info["subject"]) for a in pymupdf.open(rust / "highlight.pdf")[0].annots()]
    print("highlight:", annots)
    print("metadata:", pymupdf.open(rust / "metadata.pdf").metadata["producer"])
    swapped = pymupdf.open(rust / "swap_page.pdf")
    links = lambda doc: [(tuple(round(v, 2) for v in k["from"]), k["kind"], k.get("uri"), k.get("page"), str(k.get("to"))) for k in doc[0].get_links()]
    print("swap_page:", len(swapped), "pages; links", links(swapped), "same as PyMuPDF:", links(swapped) == links(pymupdf.open(out / "swap_page.pdf")))
    with pikepdf.open(rust / "object_streams.pdf") as doc:
        packed = sum(1 for o in doc.objects if isinstance(o, pikepdf.Stream) and o.get("/Type") == "/ObjStm")
        print("object_streams:", notes["object_streams"]["note"], "readable by pikepdf,", len(doc.pages), "pages,", packed, "left visible")
    first = pymupdf.open(rust / "rewrite_content.pdf")
    with pikepdf.open(plan["donor"]) as doc:
        for page in doc.pages:
            kept = [i for i in pikepdf.parse_content_stream(page) if str(i.operator) != "S"]
            page.obj["/Contents"] = doc.make_stream(pikepdf.unparse_content_stream(kept))
        doc.save(out / "rewrite_content.pdf")
    gaps = [int(np.abs(picture(out / "rewrite_content.pdf", i) - picture(rust / "rewrite_content.pdf", i)).max()) for i in range(len(first))]
    print("rewrite_content: largest difference from pikepdf on each page", gaps, notes["rewrite_content"]["note"])
    print("locked:", notes["locked"])
    image = pymupdf.open(plan["scan"]).extract_image(notes["extract_image"]["note"]["xref"])
    same = image["image"] == (rust / "extract_image.image").read_bytes()
    print("extract_image:", image["ext"], image["width"], image["height"], "same bytes:", same, notes["extract_image"]["note"])
    cut = pymupdf.open(plan["source"])[0].get_pixmap(clip=pymupdf.Rect(plan["paragraph"]), dpi=200, alpha=False)
    ours = np.fromfile(rust / "clip.rgb", np.uint8)
    print("clip:", (cut.width, cut.height), notes["clip"]["note"], "same pixels:", cut.samples == ours.tobytes())


{"plan": plan, "check-read": check_read, "check-edit": check_edit}[sys.argv[1]](*sys.argv[2:])
