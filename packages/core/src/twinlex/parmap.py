"""Paragraph map `paragraphs.json`: for each paragraph, its box on the source page, its box on the translated page, the source
text and the translated text.

Ordinary text paragraphs come from the BabelDOC run that translates (`babeldoc_tap` leaves two files):
  - `translate_tracking.json`: each translation item has `input` (exactly the text the proxy received, the source of
    `source_key`), `output` and `pdf_unicode` (source text);
  - `source-paragraphs.jsonl`: the paragraphs of each page with the source box, text and layout label.
Tracking items are joined to paragraphs by their source text (see `_joined`). The box on the translated page is
where the characters of the translation were really drawn (`drawn_text`).

Coordinates are normalized to 0..1 relative to the page CropBox, origin at the top left.
"""

import collections
import hashlib
import json
import re
from datetime import datetime
from pathlib import Path
from typing import TYPE_CHECKING

from . import __version__
from .babeldoc_tap import SOURCES_FILE, TRACKING_FILE
from .cjk import join_cjk, strip_cjk_spaces
from .memory import atomic_write_text, source_key

if TYPE_CHECKING:
    import pymupdf  # loaded only where a PDF is read: the reading assistant uses this module too and starts faster without it

FILE_NAME = "paragraphs.json"
VERSION = 1
STYLE_TAG_RE = re.compile(r"</?style[^>]*>")
PLACEHOLDER_RE = re.compile(r"\{v(\d+)\}")


class ILError(RuntimeError):
    pass


def paragraph_id(page: int, index: int, src_text: str) -> str:
    """Paragraph id: page number, position within the page and a short hash of the source text (the position avoids collisions
    when the same text repeats on one page)."""
    return f"p{page}-{index:02d}-{hashlib.sha1(src_text.encode('utf-8')).hexdigest()[:6]}"


def normalize_box(box: dict | list, crop: dict) -> list[float]:
    """PDF box (bottom-left origin, points) → [x0, y0, x1, y1] in 0..1, top-left origin, relative to the CropBox `crop`."""
    if isinstance(box, dict):
        x0, y0, x1, y1 = box["x"], box["y"], box["x2"], box["y2"]
    else:
        x0, y0, x1, y1 = box
    w, h = crop["x2"] - crop["x"], crop["y2"] - crop["y"]
    if w <= 0 or h <= 0:
        raise ILError("CropBox rỗng")
    clamp = lambda v: round(min(max(v, 0.0), 1.0), 5)  # noqa: E731
    return [clamp((x0 - crop["x"]) / w), clamp((crop["y2"] - y1) / h), clamp((x1 - crop["x"]) / w), clamp((crop["y2"] - y0) / h)]


def _formulas(placeholders: list[dict]) -> dict[str, str]:
    """Characters of each formula placeholder, by the N of its `{vN}`."""
    return {str(p.get("id")): p.get("formula_chars", "") for p in placeholders if p.get("type") == "formula"}


def clean_translation(output: str, placeholders: list[dict]) -> str:
    """Readable translated text: `<style>` tags removed, `{vN}` replaced with the original formula characters."""
    formulas = _formulas(placeholders)
    text = STYLE_TAG_RE.sub("", output)
    text = PLACEHOLDER_RE.sub(lambda m: formulas.get(m.group(1), ""), text)
    return re.sub(r"[ \t]+", " ", text).strip()


def _load(work_dir: Path, name: str, decode=json.loads):
    path = work_dir / name
    try:
        return decode(path.read_text(encoding="utf-8"))
    except OSError as e:
        raise ILError(f"không đọc được {name}: {e}") from e
    except ValueError as e:
        raise ILError(f"{name} không phải JSON: {e}") from e


def tracking_pairs(work_dir: Path) -> list[tuple[str, str]]:
    """(source text the proxy received, translation) of every translation item in the BabelDOC pass. Used to fill in the
    translation memory when part of the translation comes from BabelDOC's cache (on a cache hit the proxy never sees the request,
    so it cannot record it)."""
    tracking = _load(work_dir, TRACKING_FILE)
    try:
        return [(str(p["input"]), str(p["output"])) for _, p in _tracking_items(tracking)]
    except (AttributeError, KeyError, TypeError) as e:
        raise ILError(f"cấu trúc {TRACKING_FILE} đã đổi ({type(e).__name__}: {e})") from e


def _tracking_items(tracking: dict) -> list[tuple[int, dict]]:
    """(position of the page among the translated pages, translation item)."""
    pages = [(pi, pg) for kind in ("page", "cross_page", "cross_column") for pi, pg in enumerate(tracking.get(kind, []))]
    return [(pi, p) for pi, pg in pages for p in pg["paragraph"]]


def _drawn_boxes(page: "pymupdf.Page", found: list[tuple[dict, dict]], crop: dict) -> list[list[float]]:
    """Box of each translated paragraph on the output page (`found`: source paragraph, translation item). A paragraph that cannot be
    found there keeps its source box."""
    from .drawn_text import PageText, Wanted
    from .paragraph_retouch import to_box, to_rect

    boxes = [normalize_box(p["box"], crop) for p, _ in found]
    text = PageText(page)

    def wanted(box: list[float], item: dict) -> Wanted:
        formulas = _formulas(item.get("placeholders") or [])
        parts = PLACEHOLDER_RE.split(STYLE_TAG_RE.sub("", str(item["output"])))
        return Wanted(to_rect(page, box), parts[0::2], [len("".join(formulas.get(i, "").split())) for i in parts[1::2]])

    jobs = [wanted(box, item) for box, (_, item) in zip(boxes, found)]
    for i in sorted(range(len(jobs)), key=lambda i: -sum(map(len, jobs[i].texts))):  # long texts first: a short one also occurs inside them
        drawn = text.locate(jobs[i])
        if drawn is not None:
            boxes[i] = to_box(page, drawn)
    return boxes


def _joined(pages: list[dict], tracking: dict) -> list[list[tuple[dict, dict]]]:
    """For each page, its translated paragraphs in BabelDOC's order, each with its translation item. Paragraphs without an item (label
    inside a figure, number) were not translated and are left out."""
    items = _tracking_items(tracking)
    by_text: dict[str, list[int]] = collections.defaultdict(list)
    for i, (_, item) in enumerate(items):
        by_text[item["pdf_unicode"]].append(i)
    chosen: dict[tuple[int, int], int] = {}
    for pi, page in enumerate(pages):
        for n, p in enumerate(page["paragraphs"]):
            candidates = by_text.get(p["text"], [])
            if candidates:
                chosen[pi, n] = min(candidates, key=lambda i: items[i][0] != pi)  # same page first, then in order
                candidates.remove(chosen[pi, n])
    # BabelDOC reorders the characters of some paragraphs with superscripts just before translating them
    by_characters = {(items[i][0], _characters(items[i][1]["pdf_unicode"])): i for left in by_text.values() for i in left}
    for pi, page in enumerate(pages):
        for n, p in enumerate(page["paragraphs"]):
            if (pi, n) not in chosen and (i := by_characters.pop((pi, _characters(p["text"])), None)) is not None:
                chosen[pi, n] = i
    return [[(p, items[chosen[pi, n]][1]) for n, p in enumerate(page["paragraphs"]) if (pi, n) in chosen] for pi, page in enumerate(pages)]


def _characters(text: str) -> str:
    return "".join(sorted("".join(text.split())))


def read_paragraphs(work_dir: Path, translated: Path) -> list[dict]:
    """The `kind: "body"` paragraphs of a BabelDOC run, from the files `babeldoc_tap` left in `work_dir` and the translated PDF. Raises
    ILError when files are missing or their structure changed."""
    import pymupdf

    tracking = _load(work_dir, TRACKING_FILE)
    pages = _load(work_dir, SOURCES_FILE, lambda text: [json.loads(line) for line in text.splitlines()])
    records: list[dict] = []
    try:
        with pymupdf.open(str(translated)) as doc:
            for page, found in zip(pages, _joined(pages, tracking)):
                page_no = int(page["page"]) + 1  # only translated pages are listed: the position is not the page number
                for index, ((p, item), drawn) in enumerate(zip(found, _drawn_boxes(doc[page_no - 1], found, page["crop"])), start=1):
                    # Japanese: spaces at line breaks are not part of the text
                    src_text = strip_cjk_spaces(" ".join(str(item["pdf_unicode"]).split()))
                    records.append(
                        {
                            "id": paragraph_id(page_no, index, src_text),
                            "page": page_no,
                            "kind": "body",
                            "layout_label": p["layout_label"],  # BabelDOC layout label: "title" (paper title, section heading), "text"...
                            "src_box": normalize_box(p["box"], page["crop"]),
                            "dst_boxes": [drawn],
                            "src_text": src_text,
                            "dst_text": clean_translation(item["output"], item.get("placeholders") or []),
                            "source_key": source_key(str(item["input"])),
                            # source text exactly as the proxy received it (with placeholders), for manual edits and guard checks
                            "src_raw": str(item["input"]).strip(),
                            "dst_raw": str(item["output"]).strip(),  # translation with placeholders: the text the app's edit box shows
                        }
                    )
    except (AttributeError, KeyError, TypeError, IndexError) as e:
        raise ILError(f"cấu trúc dữ liệu đoạn của BabelDOC đã đổi ({type(e).__name__}: {e})") from e
    return records


def fix_rotation(rows: list[dict], kind: str, pdf: Path) -> list[dict]:
    """Bring rows of rotated pages (/Rotate) back to the unrotated frame like every other paragraph in the map (unrotated CropBox).

    Image-page blocks are read by Apple Vision from the rendered image, so they are in the displayed (rotated) frame: the box is
    converted to the unrotated frame. Contents-page rows come from PyMuPDF text (already in the unrotated frame), so only the
    page size needs fixing."""
    import pymupdf

    if not rows:
        return rows
    fixed: list[dict] = []
    with pymupdf.open(str(pdf)) as doc:
        for row in rows:
            page = doc[row["page"]] if 0 <= row["page"] < len(doc) else None
            if page is None or not page.rotation:
                fixed.append(row)
                continue
            base = page.rect * page.derotation_matrix
            out = {**row, "page_w": base.width, "page_h": base.height}
            if kind == "image":
                r = pymupdf.Rect(*row["box"]) * page.derotation_matrix
                r.normalize()
                out["box"] = [r.x0, r.y0, r.x1, r.y1]
            fixed.append(out)
    return fixed


def unrotate_box(box: list[float], degrees: float, width: float, height: float) -> list[float]:
    """Normalized box (0..1, top-left origin) in a page image straightened with Pillow `rotate(degrees)` → its bounding box in the
    image before rotation.

    Pillow rotates counter-clockwise around the image center, keeping the size; the y axis points down, so a point (x, y) measured
    from the center goes to (x cos + y sin, -x sin + y cos), and the inverse is (x' cos - y' sin, x' sin + y' cos). `width`,
    `height`: page size in points."""
    import math

    cos, sin = math.cos(math.radians(degrees)), math.sin(math.radians(degrees))
    xs, ys = [], []
    for nx, ny in ((box[0], box[1]), (box[2], box[1]), (box[0], box[3]), (box[2], box[3])):
        x, y = nx * width - width / 2, ny * height - height / 2
        xs.append((x * cos - y * sin + width / 2) / width)
        ys.append((x * sin + y * cos + height / 2) / height)
    clamp = lambda v: round(min(max(v, 0.0), 1.0), 5)  # noqa: E731
    return [clamp(min(xs)), clamp(min(ys)), clamp(max(xs)), clamp(max(ys))]


def unrotate_src_boxes(records: list[dict], angles: dict[int, float], pdf: Path) -> list[dict]:
    """Bring the `src_box` of scanned pages that OCRmyPDF straightened back to the original image frame, where the app shows the
    user's PDF.

    `angles`: {1-based page number: straightening angle (degrees)} written by `ocr_pdf`. `pdf` is the OCRed PDF, used for the page
    size. `dst_boxes` stay as they are: the translation is built on the straightened image, so that frame is the correct one.
    Pages without an angle, with angle 0, or with /Rotate set (the rendered image is rotated and no longer shares a frame with
    boxes normalized to the unrotated CropBox) are unchanged."""
    import pymupdf

    todo = {page for page, angle in angles.items() if abs(angle) > 1e-6}
    if not todo or not any(r["page"] in todo for r in records):
        return records
    sizes: dict[int, tuple[float, float]] = {}
    with pymupdf.open(str(pdf)) as doc:
        for page in todo:
            if 1 <= page <= len(doc) and not doc[page - 1].rotation:
                sizes[page] = (doc[page - 1].rect.width, doc[page - 1].rect.height)
    return [
        {**r, "src_box": unrotate_box(r["src_box"], angles[r["page"]], *sizes[r["page"]])} if r["page"] in sizes else r for r in records
    ]


def records_from_rows(kind: str, rows: list[dict], after: list[dict] | None = None) -> list[dict]:
    """`toc` or `image` paragraphs from the rows provided by `tocpage` and `imagepage`.

    Each row: {"page": 0-based index, "box": [x0, y0, x1, y1] in PDF points with top-left origin, "page_w", "page_h", "src", "dst",
    "source_key", "src_raw", "dst_raw"} (`src_raw`, `dst_raw`: the text the proxy received and its raw translation; when missing,
    `src` and `dst` are used). Both sides use the same box, because the translation is redrawn exactly where the source text was.
    `after`: paragraphs that already exist (for example BabelDOC paragraphs of the same page); the in-page position continues after
    them so paragraph ids do not collide."""
    records: list[dict] = []
    counters: collections.Counter = collections.Counter()
    for r in after or []:
        counters[r["page"] - 1] = max(counters[r["page"] - 1], int(str(r["id"]).split("-")[1]))
    for row in sorted(rows, key=lambda r: (r["page"], r["box"][1], r["box"][0])):
        w, h = row["page_w"], row["page_h"]
        if w <= 0 or h <= 0:
            continue
        x0, y0, x1, y1 = row["box"]
        clamp = lambda v: round(min(max(v, 0.0), 1.0), 5)  # noqa: E731
        box = [clamp(x0 / w), clamp(y0 / h), clamp(x1 / w), clamp(y1 / h)]
        src = " ".join(str(row["src"]).split())
        counters[row["page"]] += 1
        records.append(
            {
                "id": paragraph_id(row["page"] + 1, counters[row["page"]], src),
                "page": row["page"] + 1,
                "kind": kind,
                "layout_label": None,
                "src_box": box,
                "dst_boxes": [box],
                "src_text": src,
                "dst_text": " ".join(re.sub(r"</?b>", "", str(row["dst"])).split()),
                "source_key": row["source_key"],
                "src_raw": str(row.get("src_raw", row["src"])).strip(),
                "dst_raw": str(row.get("dst_raw", row["dst"])).strip(),
            }
        )
    return records


def title_of(records: list[dict]) -> tuple[str, str] | None:
    """(paper title, translation) from the first run of consecutive `layout_label: "title"` paragraphs on page 1 (a title often
    spans two lines and becomes two paragraphs).

    The largest text line on page 1 is not used: it is usually the arXiv stamp rotated along the left margin."""
    first = sorted((r for r in records if r.get("page") == 1 and r.get("kind") == "body"), key=lambda r: int(str(r["id"]).split("-")[1]))
    picked: list[dict] = []
    for r in first:
        if r.get("layout_label") == "title":
            picked.append(r)
        elif picked:
            break
    src = join_cjk([str(r.get("src_text", "")) for r in picked])  # a Japanese title over two lines: join without a space
    if not src:
        return None
    return src, " ".join(" ".join(str(r.get("dst_text", "")) for r in picked).split())


def merge_records(body: list[dict], extra: list[dict], replace_pages: set[int] | None = None) -> list[dict]:
    """Merge paragraphs of all kinds. `body` paragraphs on pages in `replace_pages` (1-based page numbers) are dropped: those pages
    were redrawn by `tocpage`."""
    skip = replace_pages or set()
    return [r for r in body if r["page"] not in skip] + extra


def write_map(out_dir: Path, source_pdf: str, records: list[dict], run_started_at: float, book_rev: int | None = None) -> Path:
    """Write `paragraphs.json` atomically, paragraphs sorted by page and then by position within the page.

    `book_rev` (book translated chapter by chapter): the book's commit count, the same value as in `result.json`, so it is known
    that both files belong to the same commit."""
    ordered = sorted(records, key=lambda r: (r["page"], int(r["id"].split("-")[1])))
    payload = {
        "version": VERSION,
        "source_pdf": source_pdf,
        "run_started_at": datetime.fromtimestamp(run_started_at).astimezone().isoformat(timespec="seconds"),
        "generator": f"twinlex {__version__}",
        "paragraphs": ordered,
    }
    if book_rev is not None:
        payload["book_rev"] = book_rev
    path = out_dir / FILE_NAME
    # Shape: packages/contracts/schema/paragraphs.schema.json. Written by hand, not through `contracts_io.dump`: an append
    # translation merges the paragraphs of the old map, which `read_map` does not validate one by one, so validating here would let
    # an old map with an unexpected paragraph (being carried over unchanged) break the append translation.
    atomic_write_text(path, json.dumps(payload, ensure_ascii=False, indent=1))
    return path


def read_map(out_dir: Path) -> dict | None:
    """The paragraph map if it has `version` 1 and a `paragraphs` array; paragraphs are not validated here (same as in Rust):
    whoever uses a field validates that field."""
    try:
        data = json.loads((out_dir / FILE_NAME).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return data if isinstance(data, dict) and data.get("version") == VERSION and isinstance(data.get("paragraphs"), list) else None
