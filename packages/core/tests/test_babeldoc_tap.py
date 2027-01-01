"""`babeldoc_tap`: taking the map's data out of the BabelDOC run changes nothing for BabelDOC itself. The real data is checked by the
pipeline tests of test_parmap.py; here BabelDOC's native document is a fake."""

import json
import threading
import time
from pathlib import Path
from types import SimpleNamespace

import pytest

from twinlex import babeldoc_tap as tap


class Config:
    """The part of BabelDOC's TranslationConfig that is read."""

    def __init__(self, folder: Path):
        self.output_dir = folder
        self.debug = False
        self.custom_system_prompt = "prompt"

    def get_working_file_path(self, name: str) -> Path:
        return self.output_dir / "work" / name


def test_debug_is_on_only_for_the_translation_stage(tmp_path):
    started = []
    config = tap._TrackingConfig(Config(tmp_path), lambda: started.append(True))
    assert config.debug is False and config.debug is False and not started
    assert config.custom_system_prompt == "prompt"
    assert started == [True]
    assert config.debug is True  # the read that makes BabelDOC write translate_tracking.json
    assert config.debug is False


def test_overlay_writes_reach_the_real_object(tmp_path):
    real = Config(tmp_path)
    view = tap._Overlay(real, debug=True)
    view.pages = "1-2"
    assert view.debug is True and real.debug is False and real.pages == "1-2"


class Flag:
    def __init__(self, cancelled=False):
        self.cancelled = cancelled

    def checkpoint(self):
        if self.cancelled:
            raise KeyboardInterrupt


class Document:
    """The native document: remembers the configuration `run_part` got, and reads the layout as BabelDOC does."""

    def __init__(self):
        self.config = None

    def run_part(self, context, config, executors, *rest):
        self.config = config
        service = executors["layout"].service
        service.begin([(7, None), (8, None)])
        while service.next_page() is not None:
            pass
        return "result"


class Layout:
    characters = True

    def begin(self, inputs):
        self.answers = iter([(i, f"size {n}", f"boxes {n}") for i, (n, _) in enumerate(inputs)])

    def next_page(self):
        return next(self.answers, None)


def run(tmp_path: Path, monkeypatch, write_sources=None, flag=None):
    """`run_part` on a tapped document. Returns (its result, the native document, the layouts handed to the second parse)."""
    native, seen = Document(), []

    def write(self, folder, config, executors, recorded, rest, stopped):
        seen.append(recorded.layouts)
        (folder / tap.SOURCES_FILE).write_text("half", encoding="utf-8")
        if write_sources:
            write_sources()

    monkeypatch.setattr(tap._TappedDocument, "_write_sources", write)
    document = tap._TappedDocument(None, None, native, (), {})
    monitor = SimpleNamespace(raise_if_cancelled=lambda: None)
    rest = ("stages", "paths", "writer", "assets", flag or Flag(), monitor, None)
    return document.run_part("context", Config(tmp_path), {"layout": SimpleNamespace(service=Layout())}, *rest), native, seen


def test_run_without_the_tap_folder_is_untouched(tmp_path, monkeypatch):
    result, native, seen = run(tmp_path, monkeypatch)
    assert result == "result" and type(native.config) is Config and seen == []


def test_tapped_run_records_the_layout_and_redirects_the_tracking_file(tmp_path, monkeypatch):
    folder = tmp_path / tap.TAP_DIR
    folder.mkdir()
    result, native, seen = run(tmp_path, monkeypatch)
    assert result == "result"
    assert seen == [{7: ("size 7", "boxes 7"), 8: ("size 8", "boxes 8")}]  # by page index, not by position
    assert native.config.get_working_file_path(tap.TRACKING_FILE) == folder / tap.TRACKING_FILE
    assert native.config.get_working_file_path("other.json") == tmp_path / "work" / "other.json"


def test_sources_are_read_while_the_run_waits_for_the_translation():
    reading, translated = threading.Event(), threading.Event()

    def read(_stopped):
        reading.set()
        assert translated.wait(5)

    reader = tap._SourceReader(read)
    reader.start()
    assert reading.wait(5)  # before the translation is over
    translated.set()
    reader.finish()


def test_failed_run_stops_the_reading_of_sources():
    stopped_early = []

    def read(stopped):
        while not stopped():
            time.sleep(0.01)
        stopped_early.append(True)

    reader = tap._SourceReader(read)
    reader.start()
    reader.stop()
    assert stopped_early == [True]


def fail():
    raise RuntimeError("changed structure")


def test_failure_after_the_translation_keeps_its_result(tmp_path, monkeypatch, caplog):
    (tmp_path / tap.TAP_DIR).mkdir()
    result, _, _ = run(tmp_path, monkeypatch, fail)
    assert result == "result" and "changed structure" in caplog.text
    assert not (tmp_path / tap.TAP_DIR / tap.SOURCES_FILE).exists()  # so the map step reports it instead of using half the pages


def test_cancelled_run_stays_cancelled(tmp_path, monkeypatch):
    (tmp_path / tap.TAP_DIR).mkdir()
    with pytest.raises(KeyboardInterrupt):
        run(tmp_path, monkeypatch, fail, Flag(cancelled=True))


def test_recorded_layout_answers_for_the_pages_asked():
    recorded = tap._RecordedLayout({3: ("a", "b"), 4: ("c", "d"), 5: ("e", "f")}, characters=False)
    recorded.begin([(4, None), (5, None)])
    assert [recorded.next_page(), recorded.next_page(), recorded.next_page()] == [(0, "c", "d"), (1, "e", "f"), None]


def test_page_line_keeps_only_paragraphs_babeldoc_may_translate():
    box = {"x": 1, "y": 2, "x2": 3, "y2": 4}
    title = {"DocumentText": {"debug_id": "a", "raw_layout_label": "title"}}
    page = {
        "page_number": 4,
        "cropbox": box,
        "paragraphs": [
            {"origin": title, "unicode": "chữ", "bounding_box": box},
            {"origin": {"DocumentText": {"debug_id": "", "raw_layout_label": None}}, "unicode": "số trang", "bounding_box": box},
            {"origin": {"ContentFilterHint": {}}, "unicode": "chữ ẩn", "bounding_box": box},
            {"origin": title, "unicode": None, "bounding_box": box},
        ],
    }
    assert json.loads(tap._page_line(page)) == {
        "page": 4,
        "crop": box,
        "paragraphs": [{"box": box, "text": "chữ", "layout_label": "title"}],
    }
