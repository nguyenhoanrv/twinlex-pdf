"""Golden check: does the translation pipeline still produce exactly what it produced before a refactor?

  uv run python tools/golden/golden.py record  [--baseline DIR] [--only text,toc]
  uv run python tools/golden/golden.py compare [--engine python|rust] [--baseline DIR] [--only text,toc] [--keep DIR]

No real LLM is called. Every run goes to the fake OpenAI-compatible server (packages/core/tests/support/stub_llm.py, `--stub` to point
elsewhere), which logs each request body, so the golden sees the prompts, the glossary block and the review requests
even though the stub's answers only echo the source text.

The script only drives the CLI as a subprocess and never imports the core, so it keeps working when the core moves to another
directory. `--engine python` (the default) runs `uv run twinlex`; `--engine rust` builds packages/engine and runs its `twinlex`, which
hands the commands it does not have yet to the Python core. Both are compared with the same baseline, which only Python records.

Cases, for every fixture in tools/golden/fixtures/:
  a-translate   plain translation (`--ignore-cache`, so the machine-wide pdf2zh_next cache is never hit)
  b-rebuild     `--rebuild` after writing a sample overrides.json and glossary-user.csv
  c-rebuild     `--rebuild` again with nothing changed
and for text.pdf only:
  d-append-1    translate page 1 (`--ignore-cache`)
  d-append-2    `--append --pages 2`
Rebuild and append runs do not pass `--ignore-cache`: the core rejects it with `--append`, the app never sends it
with either, and both always run their inner translation with the cache ignored.

Each case is stored as a directory of normalised files (see `normalise_*` below): every output file of the run,
the request bodies the stub received (sorted), and the `--progress-json` stream (stage events in order and the final
`done`/`error` event). The baseline directory defaults to tools/golden/baseline-<platform>; image pages go through
Apple Vision on macOS and RapidOCR elsewhere, so the Linux baseline only covers fixtures without image pages.

`compare` re-runs every case into a temporary directory and compares file by file. JSON is compared with key order
and number types (int is not float, bool is not int) kept; the one exception is `entries` of `imagepage-cache.json`,
whose order follows page completion (see UNORDERED_PATHS). Any difference prints its key path and exits 1.
"""
from __future__ import annotations

import argparse
import contextlib
import csv
import functools
import importlib.util
import io
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Iterator

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FIXTURES = HERE / "fixtures"
DEFAULT_STUB = ROOT / "packages" / "core" / "tests" / "support" / "stub_llm.py"

ALL_FIXTURES = ("text", "scan", "slides", "toc", "ja")
IMAGE_FIXTURES = {"scan", "slides"}  # pages that are only an image: OCR engine differs per platform
# Terms the stub's glossary pass "extracts" when they occur in a text chunk, so pass 0, glossary injection and
# glossary-driven rebuilds all carry real data.
STUB_TERMS = "router,routing,translation model,Optimization,Derivatives,経路選択器,翻訳モデル"
# Sample user glossary row per fixture for case b: (source, target).
USER_TERMS = {
    "text": ("router", "bộ định tuyến"),
    "scan": ("router", "bộ định tuyến"),
    "slides": ("model", "mô hình"),
    "toc": ("Derivatives", "Đạo hàm"),
    "ja": ("経路選択器", "bộ chọn đường"),
}
OVERRIDE_MARK = "[SUATAY]"
CLI_TIMEOUT_S = 1800
STUB = "openai/stub"

# Keys whose value is a wall-clock time or a random id. They are masked, never removed: the key, its position
# and its JSON type stay in the golden. This list was built from `git grep -n 'result\["[a-z_]*"\] ='`, the
# writers of runs.jsonl, review.jsonl and paragraphs.json, and two back-to-back recordings. Any other key ending
# in `_s` holds a duration in seconds (timing, segments) and is masked the same way.
MASKED_KEYS = {"elapsed_s", "started_at", "finished_at", "run_id", "run_ids", "ts", "run_started_at"}
# Files of the output directory that are not compared: the human log (timestamps on every line).
SKIPPED_FILES = {"run.log"}
BOX_DIGITS = 4


class GoldenError(RuntimeError):
    pass


# ---------------------------------------------------------------- normalisation

class Paths:
    """Absolute paths that appear in core output, mapped to stable spellings."""

    def __init__(self, out_dir: Path, work_root: Path):
        out = str(out_dir.resolve())
        self.replacements = [
            (out + os.sep, ""),
            (out, "."),
            (str(FIXTURES.resolve()), "<fixtures>"),
            (str(work_root.resolve()), "<work>"),
            (str(Path.home().resolve()), "<home>"),
        ]

    def __call__(self, text: str) -> str:
        for old, new in self.replacements:
            text = text.replace(old, new)
        return text


def mask(value: Any) -> Any:
    """`<type>` in place of the value; lists keep their length (run_ids grows by one per append or rebuild)."""
    if value is None:
        return None
    if isinstance(value, list):
        return [mask(v) for v in value]
    return f"<{type(value).__name__}>"


def normalise(value: Any, paths: Paths) -> Any:
    """Mask time and id keys, rewrite paths; keep every key, its order and the type of every number."""
    if isinstance(value, dict):
        return {k: mask(v) if (k in MASKED_KEYS or k.endswith("_s")) else normalise(v, paths) for k, v in value.items()}
    if isinstance(value, list):
        return [normalise(v, paths) for v in value]
    if isinstance(value, str):
        return paths(value)
    return value


def round_floats(value: Any) -> Any:
    if isinstance(value, float):
        return round(value, BOX_DIGITS)
    if isinstance(value, dict):
        return {k: round_floats(v) for k, v in value.items()}
    if isinstance(value, list):
        return [round_floats(v) for v in value]
    return value


def canonical(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, sort_keys=True)


def normalise_json_file(name: str, data: Any, paths: Paths) -> Any:
    data = normalise(data, paths)
    if name == "paragraphs.json":
        data = round_floats(data)
    if name == "translations.json" and isinstance(data, dict) and isinstance(data.get("items"), dict):
        # memory.TranslationMemory.put inserts in the order the proxy's worker threads finish; readers look items up by key
        data["items"] = dict(sorted(data["items"].items()))
    return data


def normalise_jsonl_file(name: str, rows: list[Any], paths: Paths) -> list[Any]:
    rows = [normalise(r, paths) for r in rows]
    if name == "review.jsonl":
        # written in the order the proxy's worker threads finish
        rows.sort(key=lambda r: (str(r.get("source_key", "")), str(r.get("status", "")), canonical(r)) if isinstance(r, dict) else ("", "", canonical(r)))
    return rows


def pdf_pages_text(path: Path) -> list[str]:
    import pypdfium2 as pdfium

    pdf = pdfium.PdfDocument(str(path))
    try:
        texts = []
        for i in range(len(pdf)):
            page = pdf[i]
            textpage = page.get_textpage()
            # PDFium reports a space at the end of a line or not depending on how the characters are grouped into operators: nobody sees it
            texts.append(re.sub(r" +(?=\n|$)", "", textpage.get_text_range().replace("\r\n", "\n")))
            textpage.close()
            page.close()
        return texts
    finally:
        pdf.close()


def snapshot_outputs(out_dir: Path, paths: Paths) -> dict[str, Any]:
    """Every file the run left in `out_dir`, normalised, keyed by the name it gets in the golden."""
    files: dict[str, Any] = {}
    for path in sorted(out_dir.iterdir()):
        name = path.name
        if path.is_dir() or name in SKIPPED_FILES:
            if path.is_dir():
                files[f"out/{name}.dir.json"] = sorted(p.name for p in path.iterdir())
            continue
        key = f"out/{name}"
        if name.endswith(".pdf"):
            files[key + ".text.json"] = [paths(t) for t in pdf_pages_text(path)]
        elif name.endswith(".jsonl"):
            rows = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]
            files[key] = normalise_jsonl_file(name, rows, paths)
        elif name.endswith(".json"):
            files[key] = normalise_json_file(name, json.loads(path.read_text(encoding="utf-8")), paths)
        else:
            files[key + ".txt"] = paths(path.read_text(encoding="utf-8"))
    files["out/files.json"] = sorted(p.name for p in out_dir.iterdir())
    return files


def normalise_events(stdout: str, paths: Paths) -> list[Any]:
    """Stage events in order without `cost_usd`, then the final `done` or `error` event whole (normalised)."""
    kept: list[Any] = []
    final = None
    for line in stdout.splitlines():
        if not line.strip():
            continue
        event = json.loads(line)
        kind = event.get("type")
        if kind == "stage":
            kept.append(normalise({k: v for k, v in event.items() if k != "cost_usd"}, paths))
        elif kind in ("done", "error"):
            final = normalise(event, paths)
        elif kind != "progress":
            raise GoldenError(f"unknown event type in --progress-json stream: {line[:200]}")
    if final is None:
        raise GoldenError("--progress-json stream has no done or error event")
    kept.append(final)
    return kept


# How the model gateway asks for the answer, not what it asks: it always streams from the provider
TRANSPORT_FIELDS = ("stream", "stream_options")


def request_body(body: dict[str, Any]) -> dict[str, Any]:
    """The request without its transport fields. JSON written by JavaScript has no `0.0`: the temperature is compared as a number."""
    kept = {k: v for k, v in body.items() if k not in TRANSPORT_FIELDS}
    if isinstance(kept.get("temperature"), int):
        kept["temperature"] = float(kept["temperature"])
    return kept


def normalise_requests(lines: list[str], paths: Paths) -> list[Any]:
    """Bodies of the requests the stub received during one run, sorted by content (requests run in parallel)."""
    bodies = []
    for line in lines:
        rec = json.loads(line)
        if rec.get("event") == "request":
            bodies.append(normalise(request_body(rec["body"]), paths))
        elif rec.get("event") is not None:
            bodies.append(normalise(rec, paths))
    return sorted(bodies, key=canonical)


# ---------------------------------------------------------------- running

def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def port_open(port: int) -> bool:
    with socket.socket() as s:
        s.settimeout(0.5)
        return s.connect_ex(("127.0.0.1", port)) == 0


def child_env() -> dict[str, str]:
    """Only what the CLI needs: no TWINLEX_* from the shell, no provider keys. Batches are not merged: which ones
    share a call depends on timing, so the requests would differ from run to run. TWINLEX_ENGINE has packages/engine translate what it
    can; the Python core does not read it."""
    return {"PATH": os.environ.get("PATH", ""), "HOME": str(Path.home()), "TMPDIR": os.environ.get("TMPDIR") or tempfile.gettempdir(),
            "OPENAI_API_KEY": "stub", "TWINLEX_MERGE_BATCHES": "1", "TWINLEX_ENGINE": "rust"}


@contextlib.contextmanager
def stub_server(stub: Path, log: Path) -> Iterator[int]:
    port = free_port()
    proc = subprocess.Popen([sys.executable, str(stub), "--port", str(port), "--log", str(log), "--terms", STUB_TERMS],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=child_env(), cwd=ROOT)
    try:
        for _ in range(100):
            if proc.poll() is not None:
                raise GoldenError(f"stub server exited early (code {proc.returncode})")
            if port_open(port):
                break
            time.sleep(0.1)
        else:
            raise GoldenError("stub server did not start listening")
        yield port
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def engine_command(engine: str) -> list[str]:
    """The command under test; the Rust one is built first, so that a compare never runs an old executable."""
    if engine == "python":
        return ["uv", "run", "twinlex"]
    manifest = ROOT / "packages" / "engine" / "Cargo.toml"
    built = subprocess.run(["cargo", "build", "--locked", "--message-format=json-render-diagnostics", "--manifest-path", str(manifest)],
                           stdout=subprocess.PIPE, text=True, check=True)
    for line in built.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == "twinlex":
            return [message["executable"]]
    raise GoldenError("cargo did not say where it put the executable twinlex")


class Runner:
    def __init__(self, command: list[str], stub_port: int, stub_log: Path, work_root: Path):
        self.command = command
        self.stub_port = stub_port
        self.stub_log = stub_log
        self.work_root = work_root

    def log_lines(self) -> list[str]:
        if not self.stub_log.exists():
            return []
        return self.stub_log.read_text(encoding="utf-8").splitlines()

    def translate(self, pdf: Path, out_dir: Path, *extra: str) -> tuple[subprocess.CompletedProcess, list[str]]:
        before = len(self.log_lines())
        cmd = [*self.command, "translate", str(pdf), "--out", str(out_dir),
               "--model", STUB, "--review-model", STUB, "--glossary-model", STUB,
               "--api-base", f"http://127.0.0.1:{self.stub_port}/v1", "--env-file", os.devnull,
               "--port", str(free_port()), "--progress-json", *extra]
        proc = subprocess.run(cmd, capture_output=True, text=True, env=child_env(), cwd=ROOT, timeout=CLI_TIMEOUT_S)
        return proc, self.log_lines()[before:]

    def case(self, pdf: Path, out_dir: Path, *extra: str) -> dict[str, Any]:
        proc, requests = self.translate(pdf, out_dir, *extra)
        paths = Paths(out_dir, self.work_root)
        if proc.returncode != 0:
            raise GoldenError(f"{pdf.name} {' '.join(extra)}: exit code {proc.returncode}\n{paths(proc.stderr[-3000:])}")
        files = snapshot_outputs(out_dir, paths)
        files["events.json"] = normalise_events(proc.stdout, paths)
        files["requests.json"] = normalise_requests(requests, paths)
        return files


def write_user_edits(fixture: str, out_dir: Path) -> None:
    """One paragraph override and one user glossary row, as the app writes them."""
    data = json.loads((out_dir / "paragraphs.json").read_text(encoding="utf-8"))
    target = next((r for r in data.get("paragraphs", []) if str(r.get("dst_raw", "")).startswith("[VI]") and "{v" not in r.get("src_raw", "")), None)
    if target is None:
        raise GoldenError(f"{fixture}: no paragraph to override in paragraphs.json")
    edited = target["dst_raw"].replace("[VI]", OVERRIDE_MARK, 1)
    overrides = {"version": 1, "items": {target["id"]: {"source_key": target["source_key"], "src_text": target["src_text"], "translation": edited}}}
    (out_dir / "overrides.json").write_text(json.dumps(overrides, ensure_ascii=False), encoding="utf-8")
    buf = io.StringIO()
    writer = csv.writer(buf, lineterminator="\n")
    writer.writerow(["source", "target", "tgt_lng"])
    writer.writerow([*USER_TERMS[fixture], "vi"])
    (out_dir / "glossary-user.csv").write_text(buf.getvalue(), encoding="utf-8")


def run_cases(command: list[str], fixtures: list[str], stub: Path, work_root: Path) -> dict[str, dict[str, Any]]:
    """{"<fixture>/<case>": {file name: normalised content}}."""
    results: dict[str, dict[str, Any]] = {}
    with stub_server(stub, work_root / "stub.jsonl") as port:
        runner = Runner(command, port, work_root / "stub.jsonl", work_root)
        for fixture in fixtures:
            pdf = FIXTURES / f"{fixture}.pdf"
            out = work_root / fixture / f"{fixture}-vi"
            out.parent.mkdir(parents=True)
            steps = [("a-translate", ("--ignore-cache",)), ("b-rebuild", ("--rebuild",)), ("c-rebuild", ("--rebuild",))]
            for case, extra in steps:
                if case == "b-rebuild":
                    write_user_edits(fixture, out)
                log(f"{fixture}/{case}")
                results[f"{fixture}/{case}"] = runner.case(pdf, out, *extra)
            if fixture == "text":
                out = work_root / "text-append" / "text-vi"
                out.parent.mkdir(parents=True)
                for case, extra in (("d-append-1", ("--pages", "1", "--ignore-cache")), ("d-append-2", ("--append", "--pages", "2"))):
                    log(f"{fixture}/{case}")
                    results[f"{fixture}/{case}"] = runner.case(pdf, out, *extra)
    leaks = [(case, name) for case, files in results.items() for name, content in files.items() if personal(json.dumps(content, ensure_ascii=False))]
    if leaks:
        raise GoldenError(f"absolute or personal paths left after normalisation: {leaks[:5]}")
    return results


def personal(text: str) -> bool:
    """Same rule as tools/check-no-personal-data.py, which CI runs on the committed baselines."""
    return bool(personal_data_checker().find_hits(text.encode("utf-8")))


@functools.lru_cache(maxsize=1)
def personal_data_checker():
    spec = importlib.util.spec_from_file_location("check_no_personal_data", ROOT / "tools" / "check-no-personal-data.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# ---------------------------------------------------------------- storage and comparison

def dump(content: Any) -> str:
    if isinstance(content, str):
        return content
    return json.dumps(content, ensure_ascii=False, indent=1) + "\n"


def write_snapshot(results: dict[str, dict[str, Any]], target: Path) -> None:
    for case, files in results.items():
        case_dir = target / case
        if case_dir.exists():
            shutil.rmtree(case_dir)
        for name, content in files.items():
            path = case_dir / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(dump(content), encoding="utf-8")


class Obj(list):
    """A JSON object read with its key order: a list of (key, value) pairs."""


def load_ordered(text: str) -> Any:
    return json.loads(text, object_pairs_hook=Obj)


# JSON objects whose key order carries no meaning: `imagepage-cache.json` entries are written in the order the
# pages finish translating (a thread pool), and the core reads the file as a dict. Key order is compared everywhere else.
UNORDERED_PATHS = {"imagepage-cache.json": {"$.entries"}}


def diff_values(a: Any, b: Any, path: str, out: list[str], unordered: frozenset[str] = frozenset()) -> None:
    if type(a) is not type(b):
        out.append(f"{path}: type {type(a).__name__} != {type(b).__name__} ({short(a)} != {short(b)})")
        return
    if isinstance(a, Obj):
        ka, kb = [k for k, _ in a], [k for k, _ in b]
        if path in unordered:
            ka, kb = sorted(ka), sorted(kb)
        if ka != kb:
            missing, extra = [k for k in ka if k not in kb], [k for k in kb if k not in ka]
            detail = f"missing {missing} extra {extra}" if missing or extra else "same keys, different order"
            out.append(f"{path}: keys differ ({detail})")
        vb = dict(b)
        for k, v in a:
            if k in vb:
                diff_values(v, vb[k], f"{path}.{k}", out, unordered)
        return
    if isinstance(a, list):
        if len(a) != len(b):
            out.append(f"{path}: length {len(a)} != {len(b)}")
        for i, (x, y) in enumerate(zip(a, b)):
            diff_values(x, y, f"{path}[{i}]", out, unordered)
        return
    if isinstance(a, str) and a != b and max(len(a), len(b)) > 160:
        at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        lo = max(0, at - 40)
        out.append(f"{path}: differs at char {at}: {json.dumps(a[lo:at + 60], ensure_ascii=False)} != {json.dumps(b[lo:at + 60], ensure_ascii=False)}")
    elif a != b:
        out.append(f"{path}: {short(a)} != {short(b)}")


def short(value: Any) -> str:
    text = json.dumps(value, ensure_ascii=False) if not isinstance(value, Obj) else "{...}"
    return text if len(text) <= 160 else text[:157] + "..."


def diff_files(baseline: Path, current: Path) -> list[str]:
    problems: list[str] = []
    names = sorted({p.relative_to(baseline).as_posix() for p in baseline.rglob("*") if p.is_file()} |
                   {p.relative_to(current).as_posix() for p in current.rglob("*") if p.is_file()})
    for name in names:
        a, b = baseline / name, current / name
        if not a.exists():
            problems.append(f"{name}: new file, not in the baseline")
            continue
        if not b.exists():
            problems.append(f"{name}: missing, the baseline has it")
            continue
        ta, tb = a.read_text(encoding="utf-8"), b.read_text(encoding="utf-8")
        if ta == tb:
            continue
        if name.endswith((".json", ".jsonl")):
            found: list[str] = []
            unordered = frozenset(UNORDERED_PATHS.get(Path(name).name, ()))
            diff_values(load_ordered(ta), load_ordered(tb), "$", found, unordered)
            if found:
                problems += [f"{name}: {d}" for d in found]
            elif not unordered:  # with order-free paths a pure reordering is expected, not a formatting problem
                problems.append(f"{name}: differs (formatting only)")
        else:
            la, lb = ta.splitlines(), tb.splitlines()
            line = next((i for i, (x, y) in enumerate(zip(la, lb)) if x != y), min(len(la), len(lb)))
            problems.append(f"{name}: line {line + 1}: {short(la[line] if line < len(la) else None)} != {short(lb[line] if line < len(lb) else None)}")
    return problems


# ---------------------------------------------------------------- CLI

def log(message: str) -> None:
    print(message, file=sys.stderr, flush=True)


def default_baseline() -> Path:
    return HERE / f"baseline-{'darwin' if sys.platform == 'darwin' else 'linux' if sys.platform.startswith('linux') else sys.platform}"


def platform_fixtures() -> list[str]:
    return list(ALL_FIXTURES) if sys.platform == "darwin" else [f for f in ALL_FIXTURES if f not in IMAGE_FIXTURES]


def parse_only(value: str | None) -> list[str]:
    if not value:
        return platform_fixtures()
    chosen = [v.strip() for v in value.split(",") if v.strip()]
    unknown = [v for v in chosen if v not in ALL_FIXTURES]
    if unknown:
        raise SystemExit(f"unknown fixture(s): {', '.join(unknown)} (known: {', '.join(ALL_FIXTURES)})")
    return chosen


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("command", choices=["record", "compare"])
    ap.add_argument("--engine", choices=["python", "rust"], default="python", help="compare: which twinlex to run (default: python)")
    ap.add_argument("--baseline", type=Path, default=None, help="baseline directory (default: tools/golden/baseline-<platform>)")
    ap.add_argument("--only", help="comma-separated fixtures (default: every fixture of this platform)")
    ap.add_argument("--stub", type=Path, default=DEFAULT_STUB, help="fake LLM server script")
    ap.add_argument("--keep", type=Path, help="compare: also write the fresh snapshot here, for inspection")
    args = ap.parse_args(argv)
    if args.command == "record" and args.engine != "python":
        ap.error("the baseline is recorded with --engine python")
    baseline = (args.baseline or default_baseline()).resolve()
    fixtures = parse_only(args.only)
    missing = [f for f in fixtures if not (FIXTURES / f"{f}.pdf").is_file()]
    if missing:
        raise SystemExit(f"fixture PDF missing: {missing}")
    if not args.stub.is_file():
        raise SystemExit(f"stub server not found: {args.stub}")
    if args.command == "compare" and not baseline.is_dir():
        raise SystemExit(f"no baseline at {baseline}; run `record` first")
    with tempfile.TemporaryDirectory(prefix="golden-") as tmp:
        work_root = Path(tmp).resolve()
        try:
            results = run_cases(engine_command(args.engine), fixtures, args.stub.resolve(), work_root)
        except (GoldenError, subprocess.SubprocessError, OSError, ValueError) as e:
            log(f"golden: run failed: {e}")
            return 2
        if args.command == "record":
            write_snapshot(results, baseline)
            log(f"recorded {len(results)} cases into {baseline}")
            return 0
        current = work_root / "snapshot"
        write_snapshot(results, current)
        if args.keep:
            write_snapshot(results, args.keep.resolve())
        problems: list[str] = []
        for case in results:
            problems += [f"{case}/{p}" for p in diff_files(baseline / case, current / case)]
        expected = {f"{f}/{c}" for f in fixtures for c in ("a-translate", "b-rebuild", "c-rebuild")} | ({"text/d-append-1", "text/d-append-2"} if "text" in fixtures else set())
        if set(results) != expected:
            problems.append(f"cases run {sorted(results)} != expected {sorted(expected)}")
    if problems:
        print(f"golden: {len(problems)} difference(s)")
        for p in problems[:200]:
            print("  " + p)
        if len(problems) > 200:
            print(f"  ... and {len(problems) - 200} more")
        return 1
    print(f"golden: {len(results)} cases match {baseline.name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
