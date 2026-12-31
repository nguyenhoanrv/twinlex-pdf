"""Progress events of a translation run.

Two modes:
  - normal: events print nothing extra, the human-readable log still goes to stdout as before;
  - JSONL (`--progress-json`): stdout holds only JSON, one event per line, flushed immediately; the human-readable log goes to stderr.

Event contract (read by the app; schema in packages/contracts/schema/progress-event.schema.json):
  {"type": "stage", "stage": "prepare|ocr|glossary|translate", "message": str, "cost_usd": float|null}
  {"type": "progress", "stage": str, "percent": float 0-100, "current": int|null, "total": int|null, "message": str, "cost_usd": float|null}
  {"type": "done", "result": <content of result.json>}
  {"type": "error", "message": str, "log_path": str|null, "cancelled": bool, "code"?: str}
New fields may only be added; the meaning of old fields never changes. Shape: packages/contracts/schema/progress-event.schema.json.
Events are built by hand, not through `contracts_io.dump`: `cost_usd` can be the integer `0` (no LLM call yet), which the model would
write as `0.0`. `done.result` is `result.json` (`contracts_io.result_data` of the `RunResult`, same key order and same values as the
file).

The `prepare` stage only occurs when a file has to be downloaded first (pipeline/steps/assets.py), once per set of files: the OCR models,
the layout model, the Japanese fonts. It comes before every call that costs money, and `percent` starts again at 0 in the stage after it.

`cost_usd` is the money (USD) this run has spent up to the moment the event is emitted: it never decreases across events, and the
last event before `done` equals `result.cost_usd`; null when some call has no known price (neither the provider nor the catalog has one) or
was paid by a plan (`result.billing`).

`code` of `error` is present when failed model calls ended the run: `auth`, `plan_limit`, `billing` or `gateway` at once (see
`llm.STOP_CODES`), `network`, `rate_limit`... at the end, because paragraphs were left untranslated (see `ProxyState.failure`).
`asset_download`: a file of the `prepare` stage could not be had.
"""

import _thread
import contextlib
import json
import os
import signal
import sys
import threading
from typing import Any, Callable

from .config import redact
from .contracts_io import RunResult, result_data

CostSource = Callable[[], float | None]

STAGES = ("prepare", "ocr", "glossary", "translate")

# Set when the app asks to cancel (SIGTERM on Unix, stdin closed on Windows). The KeyboardInterrupt that goes with it is raised once, at
# whatever instruction the main thread has reached, and can be lost there: pdf2zh_next's event stream swallows it, and Python discards an
# exception raised in a weakref callback or in a call made by a native module while it loads (importing pdf2zh_next runs both). The flag
# stays set, so `raise_if_cancelled` still stops the run.
cancel_requested = threading.Event()

# Windows: the cancel request comes from a thread (`cancel_on_stdin_eof`) and interrupts the main thread with KeyboardInterrupt; inside
# `cancel_deferred()` the interrupt is held until the end of the block.
_defer_lock = threading.Lock()
_deferring = False
_pending = False


def raise_if_cancelled() -> None:
    """Raises KeyboardInterrupt if a cancel was requested. The pipeline calls it between its steps, in the main thread."""
    if cancel_requested.is_set():
        raise KeyboardInterrupt


def request_cancel() -> None:
    """Cancels from a side thread: sets `cancel_requested`, then interrupts the main thread with KeyboardInterrupt (like SIGTERM on Unix),
    unless the main thread is inside `cancel_deferred()`: then the interrupt arrives when the block finishes."""
    global _pending
    cancel_requested.set()
    with _defer_lock:
        if _deferring:
            _pending = True
            return
    _thread.interrupt_main()


def take_stdin() -> int:
    """Moves stdin to a private descriptor, which it returns, and leaves the null device in its place. Call it before a thread that keeps
    reading stdin starts.

    On Windows, while one thread waits in a read of a pipe, every other operation on that pipe waits too, even asking what kind of file it
    is. Native libraries (numpy's OpenBLAS) ask that of stdin while they load, and so does every Python child process while it starts: with
    a read pending they hang until the app writes or closes the pipe (numpy/numpy#24290, python/cpython#78961). Child processes do not
    inherit the private descriptor."""
    private = os.dup(0)
    null = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null, 0)  # on Windows this also changes the process's standard input handle
    os.close(null)
    return private


def cancel_on_stdin_eof() -> None:
    """Windows has no SIGTERM for the app to ask for a clean stop: the app connects stdin to a pipe and closes it when the user presses
    Stop. A background thread reads and discards stdin until EOF, then calls `request_cancel`. If stdin is unreadable (not a pipe),
    nothing is watched."""
    try:
        stdin = take_stdin()
    except OSError:
        return

    def watch() -> None:
        try:
            while os.read(stdin, 4096):
                pass
        except (OSError, ValueError):
            return
        request_cancel()

    threading.Thread(target=watch, name="cancel-on-stdin-eof", daemon=True).start()


@contextlib.contextmanager
def cancel_deferred():
    """A cancel request arriving inside this block is held and handled after the block finishes: swapping a set of files is not
    interrupted midway (half new, half old is worse than either). Holds `request_cancel`'s interrupt; on Unix also blocks SIGTERM
    (Windows has no such signal)."""
    global _deferring, _pending
    blocked = {signal.SIGTERM} if hasattr(signal, "pthread_sigmask") else None
    if blocked:
        signal.pthread_sigmask(signal.SIG_BLOCK, blocked)
    with _defer_lock:
        _deferring = True
    try:
        yield
    finally:
        with _defer_lock:
            _deferring, pending, _pending = False, _pending, False
        if blocked:
            signal.pthread_sigmask(signal.SIG_UNBLOCK, blocked)
        if pending:
            _thread.interrupt_main()


class Progress:
    def __init__(self, jsonl: bool = False, out=None):
        self.jsonl = jsonl
        self._out = out if out is not None else sys.stdout
        self._lock = threading.Lock()  # pass 0 runs many threads, each JSON line must stay whole
        self._cost_source: CostSource | None = None

    def set_cost_source(self, source: CostSource | None) -> None:
        """Function returning the money spent by the current run, read on every `stage` or `progress` emit. None: nothing spent yet (0)."""
        self._cost_source = source

    def cost_usd(self) -> float | None:
        return 0.0 if self._cost_source is None else self._cost_source()

    def log(self, message: object = "") -> None:
        """Human-readable log: stdout in normal mode, stderr in JSONL mode."""
        print(redact(str(message)), file=sys.stderr if self.jsonl else sys.stdout, flush=True)

    def _emit(self, event: dict[str, Any]) -> None:
        if not self.jsonl:
            return
        line = redact(json.dumps(event, ensure_ascii=False))
        with self._lock:
            try:
                self._out.write(line + "\n")
                self._out.flush()
            except BrokenPipeError:  # the reader closed (for example `| head`): drop events, keep translating to finish the file
                self.jsonl = False

    def stage(self, name: str, message: str = "") -> None:
        self._emit({"type": "stage", "stage": name, "message": message, "cost_usd": self.cost_usd()})

    def progress(self, stage: str, percent: float, current: int | None = None, total: int | None = None, message: str = "") -> None:
        self._emit(
            {
                "type": "progress",
                "stage": stage,
                "percent": round(min(max(percent, 0.0), 100.0), 1),
                "current": current,
                "total": total,
                "message": message,
                "cost_usd": self.cost_usd(),
            }
        )

    def done(self, result: RunResult | dict[str, Any]) -> None:
        """`result` is the run's `RunResult`; a dict is passed through unchanged (tests build events from sample files)."""
        self._emit({"type": "done", "result": result_data(result) if isinstance(result, RunResult) else result})

    def error(self, message: str, log_path: object = None, cancelled: bool = False, code: str | None = None) -> None:
        event = {"type": "error", "message": message, "log_path": str(log_path) if log_path else None, "cancelled": cancelled}
        self._emit({**event, "code": code} if code else event)

    def callback(self, stage: str) -> Callable[[int, int], None]:
        """A `(current, total)` function to hand to a step that only knows how many units are done, e.g. glossary extraction by chunk."""

        def report(current: int, total: int) -> None:
            self.progress(stage, 100.0 * current / total if total else 100.0, current, total)

        return report
