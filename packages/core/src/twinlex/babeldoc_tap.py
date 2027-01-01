"""Take the data of the paragraph map out of the BabelDOC run that translates.

BabelDOC only hands out its paragraphs in debug mode, and debug mode draws frames and labels into the PDF. Running it a second time in
debug mode for the map alone cost more time than the translation run itself (without the LLM) and 4.5 GB of memory for 30 pages. Here the
one run gives everything, in the child process where pdf2zh_next runs BabelDOC:

- `translate_tracking.json` (what each paragraph sent to the translator and got back) is written by BabelDOC when `debug` is on at the
  moment its translation stage reads the configuration. That read alone answers True: every other one sees the real value, so nothing is
  drawn into the PDF and no other debug file is written.
- The source box, text and layout label of each paragraph are gone once BabelDOC has typeset the translation, so the pages are parsed
  again, a few at a time, up to the translation stage. This is cheap (about 0.03 s a page): the layout model, which is the slow part, does
  not run again, its answers were recorded. It happens in a thread while the run waits for the LLM. BabelDOC itself writes the paragraphs
  of that parse to a file ("stage capture"): a document that stopped halfway can no longer be read.

The boxes of the translation are read from the output PDF (drawn_text.py).

`install()` is called from `twinlex/__init__.py`, see after_import.py. The parent asks for the data by creating the folder `TAP_DIR` in the
output folder of the run; without it BabelDOC runs unchanged.
"""

import json
import logging
import threading
import time
from pathlib import Path
from typing import Any

from .after_import import after_import

NATIVE_MODULE = "babeldoc._rust_il"
TAP_DIR = ".map-work"
TRACKING_FILE = "translate_tracking.json"
SOURCES_FILE = "source-paragraphs.jsonl"
TRANSLATION_STAGE = "Translate Paragraphs"
LAST_STAGE_BEFORE = "styles"  # name of the stage before it in BabelDOC's stage capture
PAGES_AT_A_TIME = 4  # BabelDOC writes the pages of one parse as one JSON of several MB a page

log = logging.getLogger(__name__)


class _Overlay:
    """An object with some attributes replaced; every other attribute is read from (and written to) the object itself."""

    def __init__(self, inner, **replaced):
        self.__dict__["_inner"] = inner
        self.__dict__["_replaced"] = replaced

    def __getattr__(self, name):
        replaced = self.__dict__["_replaced"]
        return replaced[name] if name in replaced else getattr(self.__dict__["_inner"], name)

    def __setattr__(self, name, value):
        setattr(self.__dict__["_inner"], name, value)


class _TrackingConfig(_Overlay):
    """The translation configuration, with `debug` on only for the translation stage: the first read of `debug` after the read of
    `custom_system_prompt`, which that stage alone uses. `on_translation` is called at that moment."""

    def __init__(self, inner, on_translation, **replaced):
        super().__init__(inner, **replaced)
        self.__dict__["_on_translation"] = on_translation

    def __getattr__(self, name):
        if name == "custom_system_prompt":
            self.__dict__["_translating"] = True
            self.__dict__["_on_translation"]()
        elif name == "debug" and self.__dict__.pop("_translating", False):
            return True
        return super().__getattr__(name)


class _RecordedLayout:
    """Stands in for BabelDOC's LayoutService: answers with the layout the model already found for each page."""

    cleanup_methods = frozenset({"close", "close_process_pool"})

    def __init__(self, layouts: dict[int, tuple], characters: bool):
        self.layouts = layouts
        self.characters = characters
        self.flag = None
        self._answers = iter(())

    def begin(self, inputs):
        self._answers = iter([(i, *self.layouts[number]) for i, (number, _) in enumerate(inputs)])

    def next_page(self):
        return next(self._answers, None)

    def close(self):
        pass

    def close_process_pool(self):
        pass


def _record_layout(service) -> dict[int, tuple]:
    """Makes the running LayoutService note its answers: page index → (page size, layout boxes). Filled in as the run goes."""
    layouts: dict[int, tuple] = {}
    numbers: list[int] = []
    begin, next_page = service.begin, service.next_page

    def recording_begin(inputs):
        numbers[:] = [number for number, _ in inputs]
        return begin(inputs)

    def recording_next_page():
        answer = next_page()
        if answer is not None and answer[0] is not None:
            layouts[numbers[answer[0]]] = tuple(answer[1:])
        return answer

    service.begin, service.next_page = recording_begin, recording_next_page
    return layouts


class _ReachedTranslation(Exception):
    """Ends the parse of the source paragraphs where the translation stage would begin."""


class _SilentStage:
    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False

    def advance(self, n: int = 1):
        pass


class _StopAtTranslation:
    """Progress monitor of the second parse: reports nothing and stops at the translation stage."""

    def __init__(self, monitor):
        self.raise_if_cancelled = monitor.raise_if_cancelled

    def stage_start(self, name: str, total: int):
        if name == TRANSLATION_STAGE:
            raise _ReachedTranslation
        return _SilentStage()


def _page_line(page: dict) -> str:
    """One line of `SOURCES_FILE`: the paragraphs of a page that BabelDOC may translate (they have a `debug_id`), in its order."""
    paragraphs = []
    for p in page["paragraphs"]:
        origin = p["origin"].get("DocumentText")
        if origin and origin["debug_id"] and isinstance(p["unicode"], str):
            paragraphs.append({"box": p["bounding_box"], "text": p["unicode"], "layout_label": origin["raw_layout_label"]})
    return json.dumps({"page": page["page_number"], "crop": page["cropbox"], "paragraphs": paragraphs}, ensure_ascii=False)


class _SourceReader:
    """Runs `read` in a thread from the start of the translation stage: the layout of every page is known by then, and the run waits for the
    LLM. `read` gets a function that tells it to stop."""

    def __init__(self, read):
        self._read = read
        self._stopped = threading.Event()
        self._thread: threading.Thread | None = None
        self._error: Exception | None = None

    def _run(self) -> None:
        start = time.monotonic()
        try:
            self._read(self._stopped.is_set)
            log.debug("source paragraphs: %.1f s", time.monotonic() - start)
        except Exception as e:  # noqa: BLE001 - raised by `finish`
            self._error = e

    def start(self) -> None:
        if self._thread is None:
            self._thread = threading.Thread(target=self._run, name="source-paragraphs")
            self._thread.start()

    def finish(self) -> None:
        """Waits for `read`, which a document without a translation stage has not started yet, and raises its error."""
        self.start()
        assert self._thread is not None
        self._thread.join()
        if self._error is not None:
            raise self._error

    def stop(self) -> None:
        self._stopped.set()
        if self._thread is not None:
            self._thread.join()


class _TappedDocument:
    """BabelDOC's native document, with `run_part` (the whole pipeline after parsing) also leaving the map's data in the tap folder."""

    def __init__(self, native_module, parse, document, args: tuple, kwargs: dict):
        self._native, self._parse, self._args, self._kwargs = native_module, parse, args, kwargs
        self._document: Any = document

    def __getattr__(self, name):
        return getattr(self._document, name)

    def run_part(self, context, config, executors, *rest):
        folder = Path(config.output_dir) / TAP_DIR
        if not folder.is_dir():
            return self._document.run_part(context, config, executors, *rest)
        layout = executors["layout"].service
        layouts = _record_layout(layout)
        working_path = config.get_working_file_path
        flag, monitor = rest[4:6]
        reader = _SourceReader(
            lambda stopped: self._write_sources(folder, config, executors, _RecordedLayout(layouts, layout.characters), rest, stopped)
        )
        tracking = _TrackingConfig(
            config, reader.start, get_working_file_path=lambda name: folder / name if name == TRACKING_FILE else working_path(name)
        )
        try:
            result = self._document.run_part(context, tracking, executors, *rest)
        except BaseException:
            reader.stop()
            raise
        self._document = None  # the finished document is the largest object of the process: free it
        try:
            reader.finish()
        except Exception as e:  # noqa: BLE001 - the translated PDF is done: a missing map is reported by the step that reads it
            (folder / SOURCES_FILE).unlink(missing_ok=True)
            flag.checkpoint()  # a cancelled run stays cancelled
            monitor.raise_if_cancelled()
            log.warning("source paragraphs: %s: %s", type(e).__name__, e)
        return result

    def _write_sources(self, folder: Path, config, executors: dict, recorded: _RecordedLayout, rest: tuple, stopped) -> None:
        """Writes `SOURCES_FILE`, `PAGES_AT_A_TIME` pages of the run at a time."""
        from backports import zstd

        pages = json.loads(self._args[1])["pages"]
        part = Path(config.get_working_file_path("source-paragraphs.part.json.zst"))
        with open(folder / SOURCES_FILE, "w", encoding="utf-8") as out:
            for i in range(0, len(pages), PAGES_AT_A_TIME):
                if stopped():
                    return
                wanted = pages[i : i + PAGES_AT_A_TIME]
                # BabelDOC splits some table rows differently on the first page of a document: start one page early and drop that page
                self._parse_to_paragraphs(pages[max(0, i - 1) : i + PAGES_AT_A_TIME], part, config, executors, recorded, rest)
                for page in json.loads(zstd.decompress(part.read_bytes()))["pages"]:
                    if page["page_number"] in wanted:
                        out.write(_page_line(page) + "\n")
        part.unlink(missing_ok=True)

    def _parse_to_paragraphs(  # noqa: PLR0913 - the arguments of `run_part`, and the two that differ
        self, pages: list[int], part: Path, config, executors: dict, recorded: _RecordedLayout, rest: tuple
    ) -> None:
        """Parses `pages` again up to the translation stage and leaves their paragraphs in `part`. `rest`: the arguments of `run_part` from
        `stages` on."""
        from babeldoc.rust_callback_bridge import ServiceExecutor
        from babeldoc.rust_run_context import PriorityServiceDispatcher

        prepared_pdf, parser_config, font_mapper, *_ = self._args
        stages, paths, writer, assets, flag, run_monitor, *_ = rest
        monitor = _StopAtTranslation(run_monitor)
        shared = self._native.SharedContextCrossSplitPart([])  # its own counters: the run's statistics stay those of the run
        document = self._parse(
            prepared_pdf, json.dumps({**json.loads(parser_config), "pages": pages}), font_mapper, shared, flag, monitor, **self._kwargs
        )
        layout = ServiceExecutor(recorded, 1, flag, False)
        dispatchers = [PriorityServiceDispatcher(None, 1) for _ in range(2)]
        try:
            document.run_part(
                self._native.DocumentRunContext(shared, font_mapper, *dispatchers),
                _Overlay(config, skip_scanned_detection=True),  # that stage only renders pages to warn about scans
                {**executors, "layout": layout},
                *(stages, paths, writer, assets, flag, monitor, True, json.dumps({LAST_STAGE_BEFORE: str(part)})),
            )
        except _ReachedTranslation:
            return
        finally:
            layout.close()
            for dispatcher in dispatchers:
                dispatcher.close()
        raise RuntimeError(f"BabelDOC không qua bước {TRANSLATION_STAGE!r}")


def _tap(module) -> None:
    parse = module.parse_prepared_pdf_product

    def parse_prepared_pdf_product(*args, **kwargs):
        document = parse(*args, **kwargs)
        return None if document is None else _TappedDocument(module, parse, document, args, kwargs)

    module.parse_prepared_pdf_product = parse_prepared_pdf_product


def install() -> None:
    after_import(NATIVE_MODULE, _tap)
