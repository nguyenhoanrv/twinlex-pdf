"""Test how the core holds back a cancel request while it swaps a set of files into place (`events.cancel_deferred`), no network or LLM
needed.

  uv run pytest -q packages/core/tests/test_cancel_deferred.py

A cancel request from a helper thread (`request_cancel`, the Windows route: the app closes stdin) that arrives mid-block raises
KeyboardInterrupt only after the block; outside the block it arrives immediately. On Unix, a SIGTERM arriving mid-block is also handled only
after the block.
"""

import json
import signal
import subprocess
import sys
import threading
import time

import pytest

from twinlex import events


@pytest.fixture(autouse=True)
def _reset_cancel():
    # `request_cancel` interrupts the main thread through SIGINT, which does nothing while SIGINT is ignored, and a process
    # started in the background by a non-interactive shell (`cmd &`) inherits it ignored. Install Python's own handler,
    # the one an interactive run has, so the result does not depend on how pytest was launched.
    previous = signal.signal(signal.SIGINT, signal.default_int_handler)
    events.cancel_requested.clear()
    yield
    events.cancel_requested.clear()
    signal.signal(signal.SIGINT, previous)


def interrupted_during(block_work, from_thread) -> tuple[bool, bool]:
    """Run `block_work` in `cancel_deferred`, cancel mid-block; return (block ran fully, KeyboardInterrupt came after the block)."""
    events.cancel_requested.clear()
    finished = False
    try:
        with events.cancel_deferred():
            from_thread()
            block_work()
            finished = True
        time.sleep(0.5)  # the interrupt arrives at the next bytecode instruction after the block
        return finished, False
    except KeyboardInterrupt:
        return finished, True


def test_thread_cancel_inside_block(check):
    def thread_cancel():
        t = threading.Thread(target=events.request_cancel)
        t.start()
        t.join()

    finished, raised = interrupted_during(lambda: time.sleep(0.3), thread_cancel)
    check(
        finished and raised and events.cancel_requested.is_set(), "lời hủy từ luồng phụ giữa khối: khối chạy hết rồi mới KeyboardInterrupt"
    )


def test_thread_cancel_outside_block(check):
    try:
        threading.Thread(target=events.request_cancel).start()
        time.sleep(0.5)
        check(False, "lời hủy ngoài khối phải ngắt ngay")
    except KeyboardInterrupt:
        check(True, "lời hủy ngoài khối ngắt ngay")


# While the watcher waits for the app to close stdin, nothing else in the process or its children may see that pipe: on Windows
# they would hang until it closes (`events.take_stdin`).
STDIN_SCENARIO = """
import os, stat, subprocess, sys, time
from twinlex import events

events.cancel_on_stdin_eof()
child = "import os, stat; print(stat.S_ISFIFO(os.fstat(0).st_mode))"
seen = subprocess.run([sys.executable, "-c", child], capture_output=True, text=True, timeout=30).stdout.strip()
try:
    print(stat.S_ISFIFO(os.fstat(0).st_mode), seen, flush=True)
    for _ in range(300):  # short sleeps: on Unix the interrupt waits for the current one to end
        time.sleep(0.1)
    print("no cancel")
except KeyboardInterrupt:
    print("cancelled", events.cancel_requested.is_set())
"""


def test_waiting_for_stdin_to_close_hides_the_pipe(check):
    proc = subprocess.Popen([sys.executable, "-c", STDIN_SCENARIO], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    assert proc.stdin and proc.stdout
    watchdog = threading.Timer(60, proc.kill)
    watchdog.start()
    try:
        first = proc.stdout.readline().strip()
        proc.stdin.close()
        rest = proc.stdout.read().strip()
        proc.wait()
    finally:
        watchdog.cancel()
    check(first == "False False", f"tiến trình và tiến trình con không còn thấy ống stdin của app ({first!r})")
    check(rest == "cancelled True", f"đóng stdin vẫn hủy được ({rest!r})")


# Runs in a fresh single-threaded interpreter, like the old script: `cancel_deferred` blocks SIGTERM with
# pthread_sigmask, which only covers the calling thread. Once another test has left a thread behind (an HTTP client, the stub
# client), the kernel may deliver SIGTERM to that thread and Python runs the handler in the main thread inside the
# block. That limit of `cancel_deferred` in a multi-threaded process is reported separately, not fixed here.
SIGTERM_SCENARIO = """
import json, os, signal, time
from twinlex import events

def on_term(signum, frame):
    raise KeyboardInterrupt

signal.signal(signal.SIGTERM, on_term)
events.cancel_requested.clear()
finished = raised = False
try:
    with events.cancel_deferred():
        os.kill(os.getpid(), signal.SIGTERM)
        time.sleep(0.3)
        finished = True
    time.sleep(0.5)
except KeyboardInterrupt:
    raised = True
print(json.dumps({"finished": finished, "raised": raised}))
"""


@pytest.mark.skipif(not hasattr(signal, "pthread_sigmask"), reason="cần signal.pthread_sigmask (Unix)")
def test_sigterm_inside_block(check):
    proc = subprocess.run([sys.executable, "-c", SIGTERM_SCENARIO], capture_output=True, text=True, timeout=60)
    result = json.loads(proc.stdout.strip().splitlines()[-1]) if proc.returncode == 0 and proc.stdout.strip() else {}
    check(
        result.get("finished") and result.get("raised"),
        f"SIGTERM giữa khối: khối chạy hết rồi mới KeyboardInterrupt ({result or proc.stderr[-300:]})",
    )
