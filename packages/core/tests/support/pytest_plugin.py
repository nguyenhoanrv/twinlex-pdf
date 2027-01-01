"""Shared fixtures and hooks of the pytest suite, loaded once as a plugin by `packages/core/tests/conftest.py` and
`tools/build-core/checks/conftest.py` (one module instance, so the per-file check totals cover both directories).

Fixture API (tests must use these instead of spawning the stub or hard-coding ports):

  check(ok, what) -> bool
      Soft assertion, the old scripts' `check()`: prints "  ok   what" or "  FAIL what", records the failure and keeps
      going. The test fails at the end with the list of every `what` that failed. `check.require(ok, what)` is
      counted the same way but stops the test at the first failure (for scripts that used to stop early).
      The terminal summary prints, per test file, how many checks ran and passed.

  stub_llm(*, log=False, tag_file=None, terms=None, delay=None, truncate=None, fail401=False, fail401_after=None, fail402_after=None,
           fail503_after=None, no_cost=False, models=None) -> Stub
      Starts packages/core/tests/support/stub_llm.py on a free port chosen by the OS and waits until it listens. Every flag of the
      stub is a keyword (`log=True` creates a log file in a temporary directory, or pass a Path). Returns a `Stub`
      with `.url` (".../v1", for --api-base), `.port`, `.log` (Path or None) and `.requests()` (logged request
      bodies). Function scope: every stub started by the test is stopped at teardown. `stub_llm_module` is the same
      factory with module scope, for module-scoped fixtures that run the pipeline once for several tests.

  stub_module() -> module
      A fresh import of packages/core/tests/support/stub_llm.py (its globals reset), to run `stub.Handler` in a thread.

  sample(rel, sha256=None) -> Path
      Path of `samples/<rel>`, or skips the test ("cần samples/<rel>") when the file is missing or its sha256 differs.
      Mark such tests `@pytest.mark.samples` so `-m "not samples"` deselects them.

  book
      Document of the pipeline scenarios: `synthetic` (a 10-page paper built from tools/golden/fixtures/text.pdf, runs
      everywhere). A test with `@on_the_real_book_too` also runs on `bert` (samples/bert/bert.pdf, marked `samples`). See
      packages/core/tests/support/books.py for the per-document constants (file stem, title, terms, thresholds).

Markers: `samples` (needs samples/), `macos` (skipped automatically off macOS), `slow` (runs BabelDOC).

Environment: like the baseline run, every test starts without `*_API_KEY`, `TWINLEX_*`, `ANTHROPIC_*`, `OPENAI_*` and `OPENROUTER_*`
variables. Change the environment, PATH or cwd only through `monkeypatch`.
Build subprocess environments inside the test (not at import time) so they see the cleaned environment.
Model calls go through the real gateway (packages/gateway), which has to be built first: `npm run build --workspace @twinlex/gateway`.
It keeps its accounts in a file of the test session, never in the user's own.
On macOS the session also puts support/cpu-provider on PYTHONPATH, so spawned CLI processes run the layout model on
onnxruntime's CPU provider like Linux (set TWINLEX_TEST_COREML=1 to keep CoreML).
TWINLEX_TEST_CLI=<executable of packages/engine> runs the tests that start `twinlex` as a program with the Rust engine (see support/paths.py).
"""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
import subprocess
import sys
import threading
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path
from types import ModuleType

import pytest

from support.books import Book, bert_book, synthetic_book
from support.paths import SAMPLES, STUB, SUPPORT, WITH_RUST

_ENV_PREFIXES = ("TWINLEX_", "ANTHROPIC_", "OPENAI_", "OPENROUTER_")
_STUB_START_TIMEOUT_S = 90  # a cold machine (CI) imports twinlex slowly
_TOTALS: dict[str, list[int]] = {}  # test file -> [checks run, checks passed]


# ---------- environment ----------
@pytest.fixture(scope="session", autouse=True)
def _clean_env(tmp_path_factory: pytest.TempPathFactory) -> Iterator[None]:
    keep_coreml = bool(os.environ.get("TWINLEX_TEST_COREML"))  # read before the prefix sweep below removes it
    with pytest.MonkeyPatch.context() as mp:
        for name in list(os.environ):
            if name.endswith("_API_KEY") or name.startswith(_ENV_PREFIXES):
                mp.delenv(name)
        mp.setenv("TWINLEX_ACCOUNTS_FILE", str(tmp_path_factory.mktemp("accounts") / "accounts.json"))
        if WITH_RUST:
            mp.setenv("TWINLEX_ENGINE", "rust")
        if sys.platform == "darwin" and not keep_coreml:
            # CLI processes spawned by the tests run the layout model on the CPU provider; see support/cpu-provider/sitecustomize.py.
            mp.setenv("PYTHONPATH", os.pathsep.join(filter(None, [str(SUPPORT / "cpu-provider"), os.environ.get("PYTHONPATH")])))
        yield


def pytest_runtest_setup(item: pytest.Item) -> None:
    if item.get_closest_marker("macos") and sys.platform != "darwin":
        pytest.skip("cần macOS (Apple Vision)")


# ---------- check ----------
class Check:
    """Soft assertions with a count, see the module docstring."""

    def __init__(self) -> None:
        self.passed = 0
        self.failed: list[str] = []

    def __call__(self, ok: object, what: str) -> bool:
        good = bool(ok)
        print(("  ok   " if good else "  FAIL ") + what, flush=True)
        if good:
            self.passed += 1
        else:
            self.failed.append(what)
        return good

    def require(self, ok: object, what: str) -> None:
        if not self(ok, what):
            raise AssertionError(what)

    @property
    def total(self) -> int:
        return self.passed + len(self.failed)


@pytest.fixture
def check(request: pytest.FixtureRequest) -> Iterator[Check]:
    checker = Check()
    yield checker
    counts = _TOTALS.setdefault(request.node.path.name, [0, 0])
    counts[0] += checker.total
    counts[1] += checker.passed


@pytest.hookimpl(wrapper=True)
def pytest_runtest_call(item: pytest.Item) -> Iterator[None]:
    checker = getattr(item, "funcargs", {}).get("check")
    try:
        result = yield
    except BaseException as exc:
        if isinstance(checker, Check) and checker.failed and isinstance(exc, Exception):
            exc.add_note(_failure_report(checker))
        raise
    if isinstance(checker, Check) and checker.failed:
        raise AssertionError(_failure_report(checker))
    return result


def _failure_report(checker: Check) -> str:
    return f"{len(checker.failed)}/{checker.total} kiểm thất bại:\n" + "\n".join(f"  - {what}" for what in checker.failed)


def pytest_terminal_summary(terminalreporter: pytest.TerminalReporter) -> None:
    if not _TOTALS:
        return
    terminalreporter.section("lượt kiểm (check)")
    width = max(len(name) for name in _TOTALS)
    for name in sorted(_TOTALS):
        run, passed = _TOTALS[name]
        terminalreporter.write_line(f"{name:<{width}}  {passed:>5} ok / {run:>5}")
    run = sum(v[0] for v in _TOTALS.values())
    passed = sum(v[1] for v in _TOTALS.values())
    terminalreporter.write_line(f"{'tổng':<{width}}  {passed:>5} ok / {run:>5}")


# ---------- fake LLM server ----------
@dataclass
class Stub:
    url: str
    port: int
    log: Path | None
    proc: subprocess.Popen = field(repr=False)

    def requests(self) -> list[dict]:
        """Bodies of the requests logged so far (needs `log`)."""
        if self.log is None or not self.log.is_file():
            return []
        lines = (json.loads(line) for line in self.log.read_text(encoding="utf-8").splitlines() if line.strip())
        return [rec["body"] for rec in lines if rec.get("event") == "request"]

    def auths(self) -> list[str]:
        """The Authorization header of every request logged so far, POST and GET alike (needs `log`)."""
        if self.log is None or not self.log.is_file():
            return []
        lines = (json.loads(line) for line in self.log.read_text(encoding="utf-8").splitlines() if line.strip())
        return [rec["auth"] for rec in lines if rec.get("event") in ("request", "get")]

    def gets(self) -> list[str]:
        """Paths of the GET requests logged so far (needs `log`)."""
        if self.log is None or not self.log.is_file():
            return []
        lines = (json.loads(line) for line in self.log.read_text(encoding="utf-8").splitlines() if line.strip())
        return [rec["path"] for rec in lines if rec.get("event") == "get"]


class StubFactory:
    def __init__(self, workdir: Path) -> None:
        self.workdir = workdir
        self.stubs: list[Stub] = []

    def __call__(
        self,
        *,
        log: bool | Path = False,
        tag_file: Path | None = None,
        terms: str | list[str] | None = None,
        delay: float | None = None,
        truncate: str | None = None,
        fail401: bool = False,
        fail401_after: int | None = None,
        fail402_after: int | None = None,
        fail503_after: int | None = None,
        no_cost: bool = False,
        models: str | list[str] | None = None,
    ) -> Stub:
        n = len(self.stubs)
        log_path = self.workdir / f"stub-{n}.jsonl" if log is True else (Path(log) if log else None)
        cmd = [sys.executable, str(STUB), "--port", "0"]
        if log_path:
            cmd += ["--log", str(log_path)]
        if tag_file:
            cmd += ["--tag-file", str(tag_file)]
        if terms:
            cmd += ["--terms", terms if isinstance(terms, str) else ",".join(terms)]
        if delay is not None:
            cmd += ["--delay", str(delay)]
        if truncate:
            cmd += ["--truncate", truncate]
        if fail401:
            cmd.append("--fail401")
        if fail401_after is not None:
            cmd += ["--fail401-after", str(fail401_after)]
        if fail402_after is not None:
            cmd += ["--fail402-after", str(fail402_after)]
        if fail503_after is not None:
            cmd += ["--fail503-after", str(fail503_after)]
        if no_cost:
            cmd.append("--no-cost")
        if models:
            cmd += ["--models", models if isinstance(models, str) else ",".join(models)]
        stderr_path = self.workdir / f"stub-{n}.stderr"
        with stderr_path.open("wb") as stderr:
            proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=stderr, text=True)
        first_line = _read_line(proc, _STUB_START_TIMEOUT_S)
        url = first_line.rsplit(" ", 1)[-1].strip() if first_line else ""
        if not url.startswith("http://127.0.0.1:"):
            _stop(proc)
            err = stderr_path.read_text(encoding="utf-8", errors="replace")[-2000:]
            raise RuntimeError(f"stub LLM không lên (dòng đầu {first_line!r}, mã {proc.poll()}):\n{err}")
        port = int(url.split(":")[2].split("/")[0])
        stub = Stub(url=url, port=port, log=log_path, proc=proc)
        self.stubs.append(stub)
        return stub

    def close(self) -> None:
        for stub in self.stubs:
            _stop(stub.proc)


def _read_line(proc: subprocess.Popen, timeout: float) -> str:
    """First stdout line of `proc`, or "" when it exits or stays silent for `timeout` seconds."""
    box: list[str] = []
    reader = threading.Thread(target=lambda: box.append(proc.stdout.readline()), daemon=True)
    reader.start()
    reader.join(timeout)
    return box[0] if box else ""


def _stop(proc: subprocess.Popen) -> None:
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
    if proc.stdout:
        proc.stdout.close()


@pytest.fixture
def stub_llm(tmp_path_factory: pytest.TempPathFactory) -> Iterator[StubFactory]:
    factory = StubFactory(tmp_path_factory.mktemp("stub"))
    yield factory
    factory.close()


@pytest.fixture(scope="module")
def stub_llm_module(tmp_path_factory: pytest.TempPathFactory) -> Iterator[StubFactory]:
    factory = StubFactory(tmp_path_factory.mktemp("stub"))
    yield factory
    factory.close()


@pytest.fixture
def stub_module():
    def load() -> ModuleType:
        spec = importlib.util.spec_from_file_location("stub_llm_under_test", STUB)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    return load


# ---------- documents ----------
@pytest.fixture(scope="session")
def sample():
    def get(rel: str, sha256: str | None = None) -> Path:
        path = SAMPLES / rel
        if not path.is_file():
            pytest.skip(f"cần samples/{rel}")
        if sha256 and hashlib.sha256(path.read_bytes()).hexdigest() != sha256:
            pytest.skip(f"samples/{rel} sai sha256")
        return path

    return get


@pytest.fixture(scope="session", params=["synthetic"])
def book(request: pytest.FixtureRequest, tmp_path_factory: pytest.TempPathFactory, sample) -> Book:
    if request.param == "bert":
        return bert_book(sample("bert/bert.pdf"))
    return synthetic_book(tmp_path_factory.mktemp("book"))
