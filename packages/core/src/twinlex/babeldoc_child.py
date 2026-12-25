"""The child process in which pdf2zh_next runs BabelDOC.

The changes to BabelDOC (fonts, layout model, data of the paragraph map) are registered when `twinlex` is imported, and must be in place in
the child before it loads BabelDOC. A spawned child finds its target function by module name first, so a target that lives in `twinlex`
guarantees that, whatever program called the pipeline.

Starting that child takes several seconds: it imports BabelDOC and loads the layout model. `prepare` starts it while the glossary is being
extracted, when the machine only waits for the LLM; it stops before the translation, which pdf2zh_next then hands to it.
"""

import atexit
import contextlib
import importlib
import multiprocessing
import sqlite3
import threading
from pathlib import Path
from typing import Any


def translate(*args) -> None:
    from pdf2zh_next.high_level import _translate_wrapper  # the child's own copy of the module: not replaced there

    _translate_wrapper(*args)


def _load() -> None:
    """Everything the translation needs that does not depend on the document. The layout model is handed to the translation's settings."""
    importlib.import_module("pdf2zh_next.high_level")
    from babeldoc.docvision.base_doclayout import DocLayoutModel

    model = DocLayoutModel.load_available()
    DocLayoutModel.load_available = staticmethod(lambda: model)


def _wait_and_translate(job, *channels) -> None:
    try:
        with contextlib.suppress(Exception):  # the translation meets the same problem, and reports it
            _load()
        settings, file = job.recv()
    except (EOFError, KeyboardInterrupt):  # the run ended before its translation
        return
    translate(settings, file, *channels)


class _Prepared:
    """A child that waits for its translation. It stands in for the `multiprocessing` module inside pdf2zh_next, for the one translation it
    is used for: the pipes, the queue and the process pdf2zh_next asks for are the ones the child already has."""

    def __init__(self) -> None:
        self._pipes = [multiprocessing.Pipe(duplex=False), multiprocessing.Pipe(duplex=False)]  # progress, then cancel
        self._queue = multiprocessing.Queue()
        job, self._job = multiprocessing.Pipe(duplex=False)
        channels = (self._pipes[0][1], self._pipes[1][0], self._queue)
        self.process = multiprocessing.Process(target=_wait_and_translate, args=(job, *channels))
        self.process.start()
        job.close()  # the child sees the end of this pipe when the parent is gone

    def __getattr__(self, name: str) -> Any:
        return getattr(multiprocessing, name)

    def Pipe(self, duplex: bool = True):  # noqa: N802 - the name in `multiprocessing`
        assert not duplex
        return self._pipes.pop(0)

    def Queue(self):  # noqa: N802
        return self._queue

    def Process(self, target, args: tuple):  # noqa: N802
        return _Handover(self.process, self._job, args[:2])

    def stop(self) -> None:
        self.process.terminate()
        self.process.join(timeout=2)
        if self.process.is_alive():
            self.process.kill()
            self.process.join(timeout=1)
        self._job.close()


class _Handover:
    """The prepared child as pdf2zh_next sees it: `start` gives it the translation."""

    def __init__(self, process, job, order: tuple) -> None:
        self._process, self._job, self._order = process, job, order

    def start(self) -> None:
        self._job.send(self._order)

    def __getattr__(self, name: str) -> Any:
        return getattr(self._process, name)


_waiting: _Prepared | None = None


def _create_caches() -> None:
    """Creates the translation caches of BabelDOC and pdf2zh_next, which both open when they are imported.

    Switching a new file to WAL fails at once with "database is locked" when another process has it open, whatever the busy timeout, and
    this process and the child import them at the same time: the first translation on a machine then failed. A file already in WAL mode
    is not switched again."""
    for library in ("babeldoc", "pdf2zh_next"):
        with contextlib.suppress(OSError, sqlite3.Error):  # the library meets the same problem, and reports it
            path = Path.home() / ".cache" / library / "cache.v1.db"
            path.parent.mkdir(parents=True, exist_ok=True)
            with contextlib.closing(sqlite3.connect(path)) as db:
                db.execute("PRAGMA journal_mode=wal")


def prepare() -> None:
    """Starts the child early. `install` uses it for the next translation; `discard` stops it when there is none."""
    global _waiting
    discard()
    _create_caches()
    _waiting = _Prepared()
    # this process needs pdf2zh_next as well, to build its settings
    threading.Thread(target=_import_quietly, name="import-pdf2zh-next", daemon=True).start()


def _import_quietly() -> None:
    with contextlib.suppress(Exception):  # imported again where it is used, which reports the error
        importlib.import_module("pdf2zh_next.high_level")


def discard() -> None:
    """Stops a child that was prepared and never used. A process that exits waits for its children, so this must not be skipped."""
    global _waiting
    child, _waiting = _waiting, None
    if child is not None:
        child.stop()


atexit.register(discard)


def install() -> None:
    """Makes pdf2zh_next start its child with `translate`, or use the prepared one. Call it only in the parent process, before every
    translation."""
    global _waiting
    from pdf2zh_next import high_level

    high_level._translate_wrapper = translate
    child, _waiting = _waiting, None
    high_level.multiprocessing = child if child is not None and child.process.is_alive() else multiprocessing
