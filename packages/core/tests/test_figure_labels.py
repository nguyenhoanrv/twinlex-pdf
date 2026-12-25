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
import shutil
import threading
from http.server import ThreadingHTTPServer
from pathlib import Path

import cv2
import numpy as np
import pymupdf
import pytest

from support.paths import CORE
from twinlex.cli import build_parser
from twinlex.config import Settings
from twinlex.imagepage import ocr_available
from twinlex.imagepage.figures import (
    ascii_punctuation,
    find_figures,
    has_labels,
    is_code,
    translate_figures,
)
from twinlex.imagepage.translate import PageTranslator
from twinlex.llm import LLM
from twinlex.pipeline import TranslateOptions
from twinlex.review import ProxyState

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

    from types import SimpleNamespace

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
