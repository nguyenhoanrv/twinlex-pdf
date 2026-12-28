"""Test the step that translates text inside image figures of pages that have text (packages/core/src/twinlex/imagepage/figures.py),
without calling a real LLM.

  uv run pytest -q packages/core/tests/test_figure_labels.py

Builds a PDF: page 1 has a paragraph, an image diagram with labels, a noise image without text, a small logo with text; page 2 has only
one full-page image (handled by the image-page route). Checks: only the labeled diagram is redrawn; the translated labels (the stub returns
"[VI] ...") sit inside the image frame in the mono PDF;
a PDF with a different page count is skipped without changing the file; one figure failing to translate does not lose the step; an error
inside the step is recorded in result.json while the PDF stays unchanged; the --no-figure-labels flag turns the step off. The redraw part
needs an OCR engine (Apple Vision or RapidOCR); skipped without one. The LLM stub runs in a thread.
"""

import hashlib
import io
import math
import shutil
import threading
from http.server import ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace

import cv2
import numpy as np
import pymupdf
import pytest
from PIL import Image, ImageDraw, ImageFont

from support.paths import CORE
from twinlex import resource_path
from twinlex.cli import build_parser
from twinlex.config import Settings
from twinlex.imagepage import ocr_available, read_lines, rotated, translate_and_render
from twinlex.imagepage.figures import (
    ascii_punctuation,
    find_figures,
    has_labels,
    is_code,
    translate_figures,
)
from twinlex.imagepage.render import OverlayWriter
from twinlex.imagepage.translate import PageTranslator
from twinlex.imagepage.vision import Line, PageScan, recognize
from twinlex.llm import LLM
from twinlex.pipeline import TranslateOptions
from twinlex.review import ProxyState
from twinlex.tilted_box import TiltedBox, with_quad

DIAGRAM = pymupdf.Rect(150, 300, 450, 560)
NOISE = pymupdf.Rect(150, 580, 300, 700)
LOGO = pymupdf.Rect(40, 30, 140, 54)


CODE_SNIPPETS = {
    "SQL viết thường": ["select * from users", "where id > 5", "order by name", "limit 5"],
    "định nghĩa bảng": ["CREATE TABLE users (", "id bigint,", "name varchar(64),", "created_at timestamp", ");"],
    "Python": ["def get_user(user_id):", "user = cache.get(user_id)", "if user is None:", "user = db.find(user_id)", "return user"],
    "JavaScript": ["const app = express();", 'app.get("/", (req, res) => {', 'res.send("ok");', "});"],
    "shell": ["git commit -m fix", "docker run -p 80:80 nginx", "curl -X GET http://api/users", "kubectl get pods"],
    "YAML": ["version: 3", "services:", "web:", "image: nginx", "ports:", "- 80:80"],
    "HTTP": ["GET /v1/users/12 HTTP/1.1", "Host: api.example.com", "Content-Type: application/json"],
    "Redis": ["SET user:1 alice", "INCR page:views", "EXPIRE user:1 60"],
}
PROSE_LABELS = {
    "nhãn sơ đồ": ["Load balancer", "Web server", "Cache", "Database"],
    "bảng ước lượng": ["QPS = 100", "Read/write ratio", "Storage per day"],
    "các bước": ["Select a server", "Return on investment", "Order by phone", "Step 1: upload the file"],
    "trục đồ thị": ["Hour of day", "Latency (ms)", "Note: lower is better"],
}


def png(img: np.ndarray) -> bytes:
    return cv2.imencode(".png", img)[1].tobytes()


def diagram() -> np.ndarray:
    img = np.full((780, 900, 3), 255, np.uint8)
    for y, label in ((80, "Output Probabilities"), (260, "Feed Forward Layer"), (440, "Multi-Head Attention"), (620, "Input Embedding")):
        cv2.rectangle(img, (180, y - 60), (720, y + 30), (120, 200, 240), -1)
        cv2.putText(img, label, (210, y), cv2.FONT_HERSHEY_SIMPLEX, 1.4, (0, 0, 0), 3, cv2.LINE_AA)
    cv2.putText(img, "0.5", (60, 700), cv2.FONT_HERSHEY_SIMPLEX, 1.2, (0, 0, 0), 2, cv2.LINE_AA)
    return img


def make_pdf(path: Path) -> None:
    doc = pymupdf.open()
    page = doc.new_page(width=595, height=842)
    page.insert_textbox(pymupdf.Rect(72, 72, 523, 280), "The model architecture is shown in Figure 1. " * 12, fontsize=11)
    page.insert_image(DIAGRAM, stream=png(diagram()))
    rng = np.random.default_rng(1)
    page.insert_image(NOISE, stream=png(rng.integers(0, 255, (300, 380, 3), dtype=np.uint8)))
    logo = np.full((60, 250, 3), 255, np.uint8)
    cv2.putText(logo, "JOURNAL", (10, 45), cv2.FONT_HERSHEY_SIMPLEX, 1.4, (0, 0, 0), 3)
    page.insert_image(LOGO, stream=png(logo))
    full = doc.new_page(width=595, height=842)
    slide = np.full((842, 595, 3), 230, np.uint8)
    cv2.putText(slide, "Slide Title Here", (60, 200), cv2.FONT_HERSHEY_SIMPLEX, 1.5, (0, 0, 0), 3)
    full.insert_image(full.rect, stream=png(slide))
    doc.save(str(path))


def vi_text(path: Path, page: int, clip: pymupdf.Rect) -> str:
    with pymupdf.open(str(path)) as doc:
        return doc[page].get_text(clip=clip)


def test_units(check):
    from types import SimpleNamespace as NS

    code = NS(
        lines=[
            NS(text=s)
            for s in ["message = [", "{", '"role": "system",', '"content": "You are a helpful assistant."', "}, {", '"role": "user",', "]"]
        ]
    )
    chart = NS(lines=[NS(text=s) for s in ["Hour of day", "Hourly average screen-time", "PSQI total > 5", "0", "10", "20"]])
    check(not has_labels(code) and has_labels(chart), "đoạn mã chụp thành ảnh không dịch, đồ thị có nhãn thì dịch")
    sql = ["SELECT * FROM frequency_table", "WHERE query Like `prefix%`", "ORDER BY frequency DESC", "LIMIT 5"]
    bare = NS(lines=[NS(text=s) for s in sql])
    captioned = NS(lines=[NS(text=s) for s in [*sql, "Figure 13-4"]])
    check(is_code(bare) and not has_labels(bare), "câu SQL chụp thành ảnh không dịch")
    check(is_code(captioned) and has_labels(captioned), "ảnh SQL có chú thích vẫn vào bước dịch (chỉ dịch chú thích)")
    check(
        not is_code(chart) and not is_code(NS(lines=[NS(text="Where to start"), NS(text="Update service")])),
        "nhãn thường không bị coi là mã",
    )
    for kind, snippet in CODE_SNIPPETS.items():
        check(is_code(NS(lines=[NS(text=s) for s in snippet])), f"nhận ra mã: {kind}")
    for kind, labels in PROSE_LABELS.items():
        check(not is_code(NS(lines=[NS(text=s) for s in labels])), f"không coi là mã: {kind}")
    check(ascii_punctuation('"role"： "system"，(Hình １)') == '"role": "system",(Hình １)', "dấu câu toàn khổ về ASCII, chữ số giữ nguyên")
    args = build_parser().parse_args(["translate", "x.pdf", "--no-figure-labels"])
    check(args.no_figure_labels and TranslateOptions(out_dir=None).figure_labels, "cờ --no-figure-labels có, bước hình bật sẵn")


@pytest.fixture
def settings(stub_module, monkeypatch):
    """Settings pointing at the LLM stub running in the test's thread, on a free port."""
    stub = stub_module()
    server = ThreadingHTTPServer(("127.0.0.1", 0), stub.Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    monkeypatch.setenv("OPENAI_API_KEY", "stub")
    try:
        yield Settings.from_env(None, model="openai/stub", api_base=f"http://127.0.0.1:{server.server_address[1]}/v1")
    finally:
        server.shutdown()
        server.server_close()


def test_figure_labels(check, tmp_path, settings, monkeypatch):
    if not ocr_available():
        pytest.skip("cần engine OCR (Apple Vision hoặc RapidOCR)")
    tmp = tmp_path
    src = tmp / "doc.pdf"
    make_pdf(src)
    figures = find_figures(src)
    boxes = {tuple(round(v) for v in f.box) for f in figures}
    check(all(f.page == 0 for f in figures), "trang chỉ có ảnh không được nhận (đường trang ảnh lo)")
    check(tuple(round(v) for v in DIAGRAM) in boxes and tuple(round(v) for v in LOGO) not in boxes, "nhận sơ đồ, bỏ logo nhỏ")

    state = ProxyState(
        LLM(settings.model, qps=0, api_base=settings.api_base),
        LLM(settings.review_model, qps=0, api_base=settings.api_base),
        review=True,
        log_path=tmp / "review.jsonl",
    )
    glossary = CORE / "src/twinlex/data/ai-vi.csv"
    quiet = lambda *_: None  # noqa: E731
    mono = tmp / "doc.vi.mono.pdf"
    shutil.copyfile(src, mono)
    pristine = hashlib.sha256(mono.read_bytes()).hexdigest()

    def failing(*_a, **_k):
        raise RuntimeError("nhà cung cấp lỗi giả lập")

    bad = PageTranslator(state, glossary, cache_path=tmp / "bad-cache.json")
    bad.translate_page = failing
    report = translate_figures(src, [mono], figures, bad, 2, log=quiet)
    check(
        len(report["failed"]) == 1 and not report["drawn"] and hashlib.sha256(mono.read_bytes()).hexdigest() == pristine,
        "hình dịch lỗi được ghi vào failed, không hình nào vẽ thì không ghi lại file",
    )

    translator = PageTranslator(state, glossary, cache_path=tmp / "imagepage-cache.json")
    report = translate_figures(src, [mono], figures, translator, 2, log=quiet)
    check(
        [tuple(round(v) for v in d["box"]) for d in report["drawn"]] == [tuple(round(v) for v in DIAGRAM)],
        f"chỉ sơ đồ có nhãn được vẽ (được {len(report['drawn'])} hình)",
    )
    labels = [row["src"] for row in report["blocks"]]
    check(
        any("Attention" in s for s in labels) and not any(s.strip() == "0.5" for s in labels),
        f"nhãn chữ được dịch, số giữ nguyên: {labels}",
    )
    check(report["blocks"] and all(row["dst"].startswith("[VI]") for row in report["blocks"]), "hàng bản đồ đoạn mang bản dịch")
    check("[VI]" in vi_text(mono, 0, DIAGRAM), "mono: nhãn dịch nằm trong khung sơ đồ")
    check("[VI]" not in vi_text(mono, 0, pymupdf.Rect(0, 0, 595, 290)), "mono: không vẽ ra ngoài hình")
    check("[VI]" not in vi_text(mono, 1, pymupdf.Rect(0, 0, 595, 842)), "mono: trang chỉ có ảnh không bị đụng")
    check(not list(tmp.glob("*.tmp")), "không còn file tạm")

    short = tmp / "short.vi.mono.pdf"
    with pymupdf.open(str(src)) as d:
        d.select([1])
        d.save(str(short))
    before = hashlib.sha256(short.read_bytes()).hexdigest()
    report = translate_figures(src, [short], figures, translator, 2, log=quiet)
    check(
        report["skipped_outputs"] == [short.name] and hashlib.sha256(short.read_bytes()).hexdigest() == before,
        "PDF thiếu trang bị bỏ qua, file giữ nguyên",
    )

    import twinlex.imagepage.figures as figures_module
    from twinlex.pipeline import _figure_step

    def broken(*_a, **_k):
        raise RuntimeError("lỗi giả lập")

    before = hashlib.sha256(mono.read_bytes()).hexdigest()
    result, timing = {}, {}
    with monkeypatch.context() as patched:
        patched.setattr(figures_module, "translate_figures", broken)
        _figure_step(
            src,
            [mono],
            None,
            state,
            glossary,
            settings,
            TranslateOptions(out_dir=tmp),
            SimpleNamespace(log=quiet),
            timing,
            result,
            {},
            2,
            tmp,
        )
    check(
        result.get("figures", {}).get("error") == "lỗi giả lập"
        and hashlib.sha256(mono.read_bytes()).hexdigest() == before
        and "figures_s" in timing,
        "lỗi trong bước hình được ghi vào result, PDF giữ nguyên",
    )

    again = tmp / "again.vi.mono.pdf"
    shutil.copyfile(src, again)
    calls = state.stats["requests"]
    translate_figures(src, [again], figures, PageTranslator(state, glossary, cache_path=tmp / "imagepage-cache.json"), 2, log=quiet)
    check(state.stats["requests"] == calls and "[VI]" in vi_text(again, 0, DIAGRAM), "dịch lại dùng bộ nhớ đệm, không gọi LLM")


def arrow_diagram() -> bytes:
    """Two connectors with a label running along each, plus horizontal labels."""
    img = Image.new("RGB", (1600, 1100), "white")
    draw = ImageDraw.Draw(img)
    font = ImageFont.truetype(str(resource_path("data", "fonts", "NotoSans-Regular.ttf")), 40)
    for end, text in (((1100, 160), "most popular videos"), ((1100, 940), "other videos")):
        start = (600, 550)
        draw.line([start, end], fill=(40, 100, 150), width=4)
        angle = math.atan2(end[1] - start[1], end[0] - start[0])
        tile = Image.new("RGBA", (int(font.getlength(text)) + 20, 60), (0, 0, 0, 0))
        ImageDraw.Draw(tile).text((10, 5), text, font=font, fill=(0, 0, 0, 255))
        tile = tile.rotate(-math.degrees(angle), expand=True, resample=Image.Resampling.BICUBIC)
        cx = (start[0] + end[0]) / 2 + 32 * math.sin(angle)
        cy = (start[1] + end[1]) / 2 - 32 * math.cos(angle)
        img.paste(tile, (int(cx - tile.width / 2), int(cy - tile.height / 2)), tile)
    draw.text((180, 470), "User account", font=font, fill="black")
    draw.text((1180, 100), "Video servers", font=font, fill="black")
    buffer = io.BytesIO()
    img.save(buffer, "PNG")
    return buffer.getvalue()


def test_diagonal_labels(check, tmp_path):
    """A label along an arrow keeps its size and angle, and the arrow survives the redraw."""
    if not ocr_available():
        pytest.skip("cần engine OCR (Apple Vision hoặc RapidOCR)")
    box = pymupdf.Rect(60, 200, 540, 530)  # 0.3 pt per image pixel
    src, out = tmp_path / "arrows.pdf", tmp_path / "arrows.vi.mono.pdf"
    doc = pymupdf.open()
    doc.new_page(width=595, height=842).insert_image(box, stream=arrow_diagram())
    doc.save(str(src))
    shutil.copyfile(src, out)

    def translate_page(_page, _total, blocks, hint=None):
        return SimpleNamespace(outputs={b.id: f"[VI] {b.text}" for b in blocks}, missing=[])

    report = translate_figures(src, [out], find_figures(src), SimpleNamespace(translate_page=translate_page), 1, log=lambda *_: None)
    check(len(report["drawn"]) == 1, "hình được vẽ")
    with pymupdf.open(str(out)) as done:
        page = done[0]
        lines = [line for b in page.get_text("dict")["blocks"] for line in b.get("lines", [])]
        for label, slope in (("most popular videos", -1), ("other videos", 1)):
            line = next((ln for ln in lines if label in "".join(s["text"] for s in ln["spans"])), None)
            check(line is not None, f"có bản dịch của {label!r}")
            assert line is not None
            size = line["spans"][0]["size"]
            check(8 <= size <= 16, f"{label!r}: cỡ chữ gần bản gốc 12 pt (được {size:.1f})")
            check(0.4 < slope * line["dir"][1] < 0.8, f"{label!r}: vẽ nghiêng đúng chiều (hướng {line['dir']})")
        shot = page.get_pixmap(clip=box, dpi=240, alpha=False)  # one pixel per diagram pixel
    pixels = np.frombuffer(shot.samples, np.uint8).reshape(shot.h, shot.w, 3).astype(int)
    for end in ((1100, 160), (1100, 940)):
        for t in np.linspace(0.05, 0.95, 60):
            x, y = int(600 + t * (end[0] - 600)), int(550 + t * (end[1] - 550))
            patch = pixels[y - 3 : y + 4, x - 3 : x + 4]
            check(bool((np.abs(patch - (40, 100, 150)).max(axis=2) < 80).any()), f"mũi tên còn nguyên tại {(x, y)}")


def test_tilt_threshold(check):
    """A slightly sloped long line is measured along its slope; corner jitter on a short word is ignored."""

    def quad(width, height, degrees):
        a = math.radians(degrees)
        across, down = (width * math.cos(a), width * math.sin(a)), (-height * math.sin(a), height * math.cos(a))
        return [(0, 0), across, (across[0] + down[0], across[1] + down[1]), down]

    box = (0.0, 0.0, 1.0, 1.0)
    for degrees in (3, -5, 38, 70):
        check(isinstance(with_quad(box, quad(400, 40, degrees)), TiltedBox), f"dòng dài nghiêng {degrees}° được xử lý nghiêng")
    check(
        not isinstance(
            with_quad(
                box,
                quad(60, 40, 3),
            ),
            TiltedBox,
        ),
        "từ ngắn lệch 3° coi như ngang",
    )
    check(not isinstance(with_quad(box, quad(400, 40, 1)), TiltedBox), "lệch 1° coi như ngang")
    check(not isinstance(with_quad(box, quad(400, 40, 90)), TiltedBox), "chữ dọc giữ luật cũ")


def test_image_page_diagonal_labels(check, tmp_path):
    """The same labels on an image-only page, which takes the overlay route."""
    if not ocr_available():
        pytest.skip("cần engine OCR (Apple Vision hoặc RapidOCR)")
    src, out = tmp_path / "scan.pdf", tmp_path / "scan.vi.mono.pdf"
    doc = pymupdf.open()
    doc.new_page(width=480, height=330).insert_image(pymupdf.Rect(0, 0, 480, 330), stream=arrow_diagram())
    doc.save(str(src))

    def translate_page(_page, _total, blocks):
        return SimpleNamespace(outputs={b.id: f"[VI] {b.text}" for b in blocks}, missing=[], unchanged=[], cached=False)

    lines, _ = read_lines(src, [0])
    writer = OverlayWriter(src)
    try:
        translate_and_render(src, [0], lines, SimpleNamespace(translate_page=translate_page), writer, 1)
        writer.save(out)
    finally:
        writer.close()
    with pymupdf.open(str(out)) as done:
        spans = {"".join(s["text"] for s in ln["spans"]): ln for b in done[0].get_text("dict")["blocks"] for ln in b.get("lines", [])}
    for label in ("most popular videos", "other videos"):
        line = next((ln for text, ln in spans.items() if label in text), None)
        assert line is not None, f"thiếu {label!r}: {list(spans)}"
        check(8 <= line["spans"][0]["size"] <= 16 and abs(line["dir"][1]) > 0.4, f"{label!r}: đúng cỡ và vẽ nghiêng")


def test_crooked_scan_stays_in_layout(check):
    """A page whose lines all slope alike is a crooked scan, not a set of diagonal labels."""
    img = Image.new("RGB", (1600, 900), "white")
    draw = ImageDraw.Draw(img)
    font = ImageFont.truetype(str(resource_path("data", "fonts", "NotoSans-Regular.ttf")), 40)
    for n in range(5):
        draw.text((200, 200 + 70 * n), "the system comprises three main components here", font=font, fill="black")
    pixels = np.ascontiguousarray(np.array(img.rotate(3, fillcolor="white", resample=Image.Resampling.BICUBIC))[:, :, ::-1])
    if not ocr_available():
        pytest.skip("cần engine OCR (Apple Vision hoặc RapidOCR)")
    scan = PageScan(0, pixels, 480, 270, (0, 0), (0.3, 0.3))
    scan.lines = [Line(t, c, b, scan.to_pt(b), w) for t, c, b, w in recognize(pixels)]
    _, labels, texts = rotated.split(scan)
    check(not labels and texts, f"trang lệch 3° vẫn đi đường thường ({len(labels)} dòng bị coi là nghiêng)")
