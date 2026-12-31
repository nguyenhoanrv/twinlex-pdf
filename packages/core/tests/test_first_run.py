"""The first translation on a machine that has none of the files the app downloads (pipeline/steps/assets.py).

  uv run pytest -q packages/core/tests/test_first_run.py

The slow tests run the real command with an empty home folder and no network except the fake LLM: the error the app reads, and the promise
that nothing was paid for.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path
from types import SimpleNamespace

import pymupdf
import pytest

from support.paths import CORE, FIXTURES
from twinlex import downloads, events
from twinlex.pipeline.steps import assets


class Recorder:
    """Stands in for `Progress`."""

    def __init__(self) -> None:
        self.events: list[tuple] = []

    def stage(self, name: str, message: str = "") -> None:
        self.events.append(("stage", name, message))

    def progress(self, stage: str, percent: float, current=None, total=None, message: str = "") -> None:
        self.events.append(("progress", stage, percent, message))

    def log(self, message: object = "") -> None:
        pass


@pytest.fixture
def wanted(monkeypatch: pytest.MonkeyPatch) -> list[str]:
    """Every package is missing; `ensure` only notes which one was asked for and reports progress in small steps."""
    asked: list[str] = []

    def ensure(package, progress=None, cancel=None) -> None:
        asked.append(package.what)
        time.sleep(0.01)
        for done in range(0, 1001, 4):
            progress(done, 1000)

    monkeypatch.setattr(downloads, "missing", lambda package: list(package.files))
    monkeypatch.setattr(downloads, "ensure", ensure)
    monkeypatch.setattr(assets, "japanese_fonts_present", lambda: False)
    return asked


def context(pdf: Path = FIXTURES / "text.pdf", source_lang: str = "en", image_pages=(), text_pages=(0,), figure_labels: bool = True):
    return SimpleNamespace(
        progress=Recorder(),
        source=pdf,
        selected=None,
        image_pages=list(image_pages),
        text_pages=list(text_pages),
        opts=SimpleNamespace(source_lang=source_lang, figure_labels=figure_labels),
        run=SimpleNamespace(download_s=0.0),
        start=100.0,
    )


LAYOUT, OCR, FONTS = downloads.LAYOUT_MODEL.what, downloads.OCR_MODELS.what, downloads.JAPANESE_FONTS.what


def test_layout_model_and_its_events(wanted: list[str]) -> None:
    ctx = context()
    assets.before_layout(ctx)
    assert wanted == [LAYOUT]
    message = "Đang tải phần nhận diện bố cục (75 MB, chỉ một lần)"
    assert ctx.progress.events[0] == ("stage", "prepare", message)
    percents = [e[2] for e in ctx.progress.events[1:]]
    assert percents == sorted(set(percents)) and percents[-1] == 100 and len(percents) == 101  # one event per percent, not per chunk


def test_what_each_document_needs(wanted: list[str], monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    def asked_by(step, ctx) -> list[str]:
        wanted.clear()
        step(ctx)
        return list(wanted)

    assert asked_by(assets.before_layout, context(source_lang="ja")) == [LAYOUT, FONTS]
    assert asked_by(assets.before_layout, context(image_pages=[0], text_pages=[])) == []  # nothing goes through BabelDOC
    monkeypatch.setenv("TWINLEX_IMAGE_OCR", "rapid")
    assert asked_by(assets.before_reading_images, context()) == [OCR]  # text inside figures is read after the paid part
    assert asked_by(assets.before_reading_images, context(figure_labels=False)) == []
    assert asked_by(assets.before_reading_images, context(figure_labels=False, image_pages=[0])) == [OCR]

    doc = pymupdf.open()
    doc.new_page().insert_text((72, 72), "The method of 山﨑 (2019).", fontname="japan", fontsize=11)
    pdf = tmp_path / "rare-kanji.pdf"
    doc.save(pdf)
    assert asked_by(assets.before_layout, context(pdf)) == [LAYOUT, FONTS]  # no shipped font has that character


def test_nothing_is_said_when_the_files_are_there(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(downloads, "missing", lambda package: [])
    ctx = context(source_lang="ja")
    assets.before_layout(ctx)
    assert ctx.progress.events == []


def test_download_time_is_not_the_run_s(wanted: list[str], monkeypatch: pytest.MonkeyPatch) -> None:
    """The app estimates the next translation from how long this one took."""
    ctx = context(source_lang="ja")
    assets.before_layout(ctx)
    assert ctx.run.download_s >= 0.02 and ctx.start == pytest.approx(100.0 + ctx.run.download_s)

    def fail(package, progress=None, cancel=None) -> None:
        time.sleep(0.01)
        raise downloads.DownloadError("mất mạng")

    monkeypatch.setattr(downloads, "ensure", fail)
    ctx = context()
    with pytest.raises(downloads.DownloadError):
        assets.before_layout(ctx)
    assert ctx.run.download_s >= 0.01

    monkeypatch.setattr(downloads, "missing", lambda package: [])
    ctx = context()
    assets.before_layout(ctx)
    assert (ctx.run.download_s, ctx.start) == (0.0, 100.0)


def test_cancel_flag_reaches_the_download(monkeypatch: pytest.MonkeyPatch) -> None:
    def ensure(package, progress=None, cancel=None) -> None:
        assert cancel is events.cancel_requested
        raise downloads.Cancelled()

    monkeypatch.setattr(downloads, "missing", lambda package: list(package.files))
    monkeypatch.setattr(downloads, "ensure", ensure)
    with pytest.raises(KeyboardInterrupt):
        assets.before_layout(context())


def test_damaged_japanese_font_is_repaired_for_an_english_document(wanted: list[str], monkeypatch: pytest.MonkeyPatch) -> None:
    """BabelDOC would find it damaged after the paid calls: the font is in its table because the file is there."""
    monkeypatch.setattr(assets, "japanese_fonts_present", lambda: True)
    assets.before_layout(context())
    assert wanted == [LAYOUT, FONTS]


def test_language_detection_is_announced_after_the_download(wanted: list[str], monkeypatch: pytest.MonkeyPatch) -> None:
    progress = Recorder()
    assets.before_detecting_language(progress)
    assert progress.events[-1][:2] == ("stage", "ocr")
    monkeypatch.setattr(downloads, "missing", lambda package: [])
    progress = Recorder()
    assets.before_detecting_language(progress)
    assert progress.events == []


def offline_run(stub, home: Path, pdf: Path, out: Path, *extra: str) -> tuple[int, list[dict]]:
    closed = "http://127.0.0.1:9"
    env = {k: v for k, v in os.environ.items() if not k.lower().endswith("_proxy")}
    env.update({"HOME": str(home), "USERPROFILE": str(home), "OPENAI_API_KEY": "stub", "NO_PROXY": "127.0.0.1,localhost"})
    env.update({name: closed for name in ("HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY")})
    cmd = [sys.executable, "-m", "twinlex.cli", "translate", str(pdf), "--out", str(out), "--model", "openai/stub", "--api-base", stub.url]
    proc = subprocess.run([*cmd, "--progress-json", *extra], env=env, cwd=CORE, capture_output=True, text=True, timeout=300)
    return proc.returncode, [json.loads(line) for line in proc.stdout.splitlines()]


@pytest.mark.slow
@pytest.mark.parametrize(
    ("name", "missing_file"),
    [("text", "doclayout_yolo_docstructbench_imgsz1024.onnx"), ("scan", "PP-OCRv6_det_small.onnx")],  # scan: OCR finds the language first
)
def test_first_run_without_network(stub_llm, tmp_path: Path, name: str, missing_file: str) -> None:
    stub = stub_llm(log=True)
    home = tmp_path / "home"
    home.mkdir()
    code, events = offline_run(stub, home, FIXTURES / f"{name}.pdf", tmp_path / "out", *(["--no-figure-labels"] if name == "text" else []))
    assert code == 1
    assert events[0]["type"] == "stage" and events[0]["stage"] == "prepare"
    last = events[-1]
    assert last["type"] == "error" and last["code"] == "asset_download" and missing_file in last["message"]
    assert stub.requests() == []
