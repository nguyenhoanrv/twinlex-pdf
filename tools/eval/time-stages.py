"""Where the time of a translation goes, step by step, with the fake LLM (no API cost, and no waiting for a real one).

  uv run --project tools/eval python tools/eval/time-stages.py samples/bert/bert.pdf samples/scan/attention-scanned.pdf
  uv run --project tools/eval python tools/eval/time-stages.py samples/bert/bert.pdf --runs 2 --json out.json

Runs `twinlex translate --progress-json --ignore-cache` with the Rust engine, one document at a time, and stamps every line it writes:
the JSON events on stdout and the "== ..." headings of the readable log on stderr. Only the last of `--runs` is reported, so the
operating system's file cache is warm.

Time between two lines belongs to the step of the first one, except between two progress events: BabelDOC reports progress after doing the
work, so that time belongs to the step of the second one.
"""

import argparse
import json
import os
import queue
import re
import subprocess
import sys
import tempfile
import threading
import time
from collections import defaultdict
from pathlib import Path

from engine import ENGINE, cargo

STARTUP = "Khởi động lõi"

Mark = tuple[float, str, str]  # (seconds since the start, "progress" | "step" | "end", label)


def label_of(event: dict) -> str:
    """The message without its counter ("AI đang dịch: 3/90 đoạn"), or the stage when a step reports numbers only."""
    message = re.sub(r":? *\d+/\d+.*$", "", event.get("message") or "")
    return message or f"({event.get('stage')})"


def read_events(stream, start: float, marks: "queue.Queue[Mark]") -> None:
    for line in stream:
        at = time.monotonic() - start
        event = json.loads(line)
        if event["type"] == "error":
            print(f"  lỗi: {event['message']}", file=sys.stderr)
        elif event["type"] in ("stage", "progress"):
            marks.put((at, "progress" if event["type"] == "progress" else "step", label_of(event)))


def read_log(stream, start: float, marks: "queue.Queue[Mark]", log: Path) -> None:
    with open(log, "w", encoding="utf-8") as f:
        for line in stream:
            f.write(line)
            if line.startswith("== "):
                heading = re.split(r" -> | http|: |\(", line[3:].strip())[0].strip()  # no paths, addresses or details
                marks.put((time.monotonic() - start, "step", heading))


def share_out(marks: list[Mark]) -> dict[str, float]:
    """Seconds per label; `marks` is sorted by time and ends with an "end" mark. The parts add up to the whole run."""
    spent: dict[str, float] = defaultdict(float)
    previous: Mark = (0.0, "step", STARTUP)
    for mark in marks:
        owner = mark if previous[1] == mark[1] == "progress" else previous
        spent[owner[2]] += mark[0] - previous[0]
        previous = mark
    return dict(spent)


def build() -> tuple[str, str]:
    """The engine and the fake LLM, as the app has them."""
    command = cargo("build", "--release", "--locked", "--quiet", "--bin", "twinlex", "--example", "stub_llm", "--message-format=json")
    done = subprocess.run(command, cwd=ENGINE, stdout=subprocess.PIPE, encoding="utf-8")
    if done.returncode:
        sys.exit(f"Lỗi: cargo thoát mã {done.returncode}")
    built = {line["target"]["name"]: line.get("executable") for line in map(json.loads, done.stdout.splitlines()) if line.get("executable")}
    return built["twinlex"], built["stub_llm"]


def run_once(engine: str, pdf: Path, url: str, work: Path, extra: list[str]) -> tuple[float, dict[str, float], dict]:
    out = work / pdf.stem
    cmd = [engine, "translate", str(pdf), "--out", str(out), "--model", "openai/stub", "--api-base", url,
           "--progress-json", "--ignore-cache", *extra]
    env = {**os.environ, "OPENAI_API_KEY": "stub", "TWINLEX_ENGINE": "rust"}
    marks: queue.Queue[Mark] = queue.Queue()
    start = time.monotonic()
    proc = subprocess.Popen(cmd, cwd=work, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
    readers = [threading.Thread(target=read_events, args=(proc.stdout, start, marks)),
               threading.Thread(target=read_log, args=(proc.stderr, start, marks, work / f"{pdf.stem}.log"))]
    for reader in readers:
        reader.start()
    code = proc.wait()
    total = time.monotonic() - start
    for reader in readers:
        reader.join()
    if code:
        sys.exit(f"Lỗi: dịch {pdf} thoát mã {code}, xem {work / f'{pdf.stem}.log'}")
    ordered = sorted(marks.queue) + [(total, "end", "")]
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    return total, share_out(ordered), result.get("timing") or {}


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("pdf", nargs="+", type=Path)
    ap.add_argument("--runs", type=int, default=2, help="số lần chạy mỗi file, chỉ báo lần cuối")
    ap.add_argument("--json", type=Path, help="ghi thêm số liệu vào file này")
    ap.add_argument("--extra", nargs=argparse.REMAINDER, default=[], help="cờ thêm cho lệnh translate (đặt cuối cùng)")
    args = ap.parse_args()

    work = Path(tempfile.mkdtemp(prefix="time-stages."))
    engine, stub_llm = build()
    stub = subprocess.Popen([stub_llm, "--port", "0"], stdout=subprocess.PIPE, text=True)
    report = {}
    try:
        found = re.search(r"http://\S+", stub.stdout.readline())
        if not found:
            sys.exit("Lỗi: LLM giả không lên")
        url = found[0].rstrip("/")
        url = url if url.endswith("/v1") else f"{url}/v1"
        for pdf in args.pdf:
            for n in range(args.runs):
                total, spent, timing = run_once(engine, pdf.resolve(), url, work, args.extra)
                print(f"-- {pdf.name} lần {n + 1}: {total:.1f}s", file=sys.stderr, flush=True)
            report[pdf.name] = {"total_s": total, "steps": spent, "timing": timing}
            print(f"\n{pdf.name}: {total:.1f} giây   {json.dumps(timing)}")
            for name, seconds in sorted(spent.items(), key=lambda item: -item[1]):
                print(f"  {seconds:7.2f}  {100 * seconds / total:5.1f}%  {name}")
    finally:
        stub.terminate()
        stub.wait()
    if args.json:
        args.json.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"\nlog trong {work}")


if __name__ == "__main__":
    main()
