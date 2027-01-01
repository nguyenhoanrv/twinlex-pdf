"""Test `twinlex translate --progress-json` through a fake LLM server (no API spend).

Run:  uv run pytest -q packages/core/tests/test_progress_json.py

Six scenarios (1 to 4 on the first 2 pages of PDFs with a text layer: the synthetic book; 5 and 6 on
image-only pages, needing samples/ and macOS with Apple Vision):
  1. full run: every stdout line is JSON, there is progress for the translate stage with a non-decreasing percent,
     it ends with `done` whose `outputs` exist and result.json has status ok; every stage and progress event has a non-decreasing
     `cost_usd`, the last event before `done` equals `result.cost_usd`, runs.jsonl has one ok line with the same run_id and cost; a PDF
     with text does not call Vision;
  2. SIGTERM during the glossary extraction stage: exits with code 130 within 10 seconds, no child process left, status cancelled,
     runs.jsonl has a cancelled line;
  3. SIGTERM during the translation stage: same as above;
  4. translate again into a directory that already has a good translation, then cancel: result.json is still the good one, the cancelled
     run is written to last-run.json;
  5. image-only PDF (slides) and a mixed document (2 BERT pages + 1 slide): the redraw route, all three stages ocr, glossary, translate,
     same page count and page size, result.json has image_pages;
  6. SIGTERM during the Vision text reading stage and during the image-page translation stage: exits with code 130, status cancelled.
`test_cancel_survives_lost_interrupt`: the KeyboardInterrupt raised for SIGTERM is discarded by the code it lands in; the run still stops.
`test_scan_full_run` uses the sample scan (OCR with RapidOCR, the first run needs network to download the model) and additionally checks
the ocr stage events.
The checks stop at the first error (`check.require`), like the old script.
"""

import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest

from support.paths import CLI, CORE

TRANSLATE = [*CLI, "translate"]

# The CLI, with SIGTERM arriving inside a weakref callback right before the first call of a function: Python discards an exception raised
# there. Importing a module runs such callbacks (importlib's module locks), and native modules discard exceptions the same way.
LOST_INTERRUPT_CLI = """
import importlib, os, signal, sys, weakref
from twinlex import cli

module, _, name = sys.argv.pop(1).rpartition(".")
owner = importlib.import_module(module)
original = getattr(owner, name)

class Target:
    pass

def cancel(_ref):
    os.kill(os.getpid(), signal.SIGTERM)
    for _ in range(1000):  # the handler runs, and raises, between two instructions of this callback
        pass

def patched(*args, **kwargs):
    setattr(owner, name, original)
    target = Target()
    ref = weakref.ref(target, cancel)
    del target
    print("interrupt lost before", name, file=sys.stderr, flush=True)  # not reached if the exception got out
    return original(*args, **kwargs)

setattr(owner, name, patched)
cli.main()
"""


def descendants(pid: int) -> set[int]:
    table = subprocess.run(["ps", "-A", "-o", "pid=,ppid="], capture_output=True, text=True, check=True).stdout.split()
    children: dict[int, list[int]] = {}
    for child, parent in zip(map(int, table[0::2]), map(int, table[1::2])):
        children.setdefault(parent, []).append(child)
    found, todo = set(), [pid]
    while todo:
        for child in children.get(todo.pop(), []):
            if child not in found:
                found.add(child)
                todo.append(child)
    return found


def alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def spawn(
    api_base: str, pdf: Path, out: Path, extra: list[str], pages: str | None = "1-2", cli: list[str] = TRANSLATE, stderr=subprocess.DEVNULL
) -> subprocess.Popen:
    cmd = [
        *cli,
        str(pdf),
        *(["--pages", pages] if pages else []),
        "--out",
        str(out),
        "--progress-json",
        "--model",
        "openai/stub",
        "--api-base",
        api_base,
        *extra,
    ]
    return subprocess.Popen(cmd, cwd=CORE, env={**os.environ, "OPENAI_API_KEY": "stub"}, stdout=subprocess.PIPE, stderr=stderr, text=True)


def read_events(proc: subprocess.Popen):
    assert proc.stdout is not None
    for line in proc.stdout:
        try:
            yield json.loads(line)
        except json.JSONDecodeError:
            raise AssertionError(f"dòng stdout không phải JSON: {line!r}")


def full_run(check, api_base: str, pdf: Path, out: Path, scan: bool) -> None:
    print("1. chạy trọn vẹn")
    proc = spawn(api_base, pdf, out, [])
    events = list(read_events(proc))
    check.require(proc.wait() == 0, "thoát mã 0")
    kinds = [e["type"] for e in events]
    check.require(kinds[-1] == "done" and kinds.count("done") == 1, "kết thúc bằng đúng một sự kiện done")
    stages = [e["stage"] for e in events if e["type"] == "stage"]
    # scan on macOS: Vision reads first to detect dense-text document pages, then OCRmyPDF; one `ocr` event per step
    # (the app goes back to 0% and changes the description, keeping the step's start time). Merge consecutive events of the same stage
    # before comparing.
    order = [s for i, s in enumerate(stages) if i == 0 or s != stages[i - 1]]
    check.require(order == (["ocr"] if scan else []) + ["glossary", "translate"], f"thứ tự giai đoạn {stages}")
    translate = [e["percent"] for e in events if e["type"] == "progress" and e["stage"] == "translate"]
    check.require(
        len(translate) >= 2 and translate == sorted(translate) and translate[-1] == 100.0,
        f"percent của translate không giảm ({len(translate)} mẫu, cuối {translate[-1]})",
    )
    result = events[-1]["result"]
    check.require(bool(result["outputs"]) and all(Path(p).exists() for p in result["outputs"]), "outputs tồn tại")
    on_disk = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check.require(
        on_disk["status"] == "ok" and on_disk["pages"] == "1-2" and on_disk["version"], "result.json có status ok, pages, version"
    )
    check.require(
        on_disk["model"] == "openai/stub" and on_disk["total_pages"] > 2 and on_disk["finished_at"],
        "result.json có model, total_pages, finished_at",
    )
    ticks = [e for e in events if e["type"] in ("stage", "progress")]
    costs = [e.get("cost_usd", "thiếu") for e in ticks]
    check.require(
        all(isinstance(c, (int, float)) for c in costs) and costs == sorted(costs),
        f"mọi stage và progress có cost_usd không giảm ({len(costs)} sự kiện)",
    )
    check.require(
        costs[-1] == result["cost_usd"] == on_disk["cost_usd"],
        f"cost_usd của sự kiện cuối trước done bằng result.cost_usd ({costs[-1]} / {on_disk['cost_usd']})",
    )
    runs = [json.loads(line) for line in (out / "runs.jsonl").read_text(encoding="utf-8").splitlines()]
    check.require(
        len(runs) == 1
        and runs[0]["status"] == "ok"
        and runs[0]["run_id"] == on_disk["run_id"]
        and runs[0]["cost_usd"] == on_disk["cost_usd"],
        "runs.jsonl có một dòng ok cùng run_id và tiền với result.json",
    )


def cancel_run(
    check,
    api_base: str,
    pdf: Path,
    out: Path,
    stage: str,
    extra: list[str],
    result_file: str = "result.json",
    pages: str | None = "1-2",
    delay: float | None = None,
) -> None:
    print(f"cancel giữa giai đoạn {stage}")
    proc = spawn(api_base, pdf, out, extra, pages)
    tree: set[int] = set()
    sent = 0.0
    for event in read_events(proc):
        if not sent and event["type"] == "progress" and event["stage"] == stage:
            time.sleep(delay if delay is not None else 0.5 if stage == "glossary" else 1.5)  # so the child processes have time to spawn
            tree = descendants(proc.pid)
            os.kill(proc.pid, signal.SIGTERM)
            sent = time.monotonic()
    check.require(bool(sent), f"đã thấy progress của {stage} để gửi SIGTERM")
    try:
        code = proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        raise AssertionError("không thoát trong 10 giây sau SIGTERM")
    check.require(code == 130, f"thoát mã 130 (được {code}) sau {time.monotonic() - sent:.1f}s")
    time.sleep(1.0)
    left = [p for p in tree if alive(p)]
    check.require(not left, f"không còn tiến trình con ({len(tree)} tiến trình đã theo dõi, còn {left})")
    written = json.loads((out / result_file).read_text(encoding="utf-8"))
    check.require(written["status"] == "cancelled", f"{result_file} có status cancelled")
    runs = [json.loads(line) for line in (out / "runs.jsonl").read_text(encoding="utf-8").splitlines()]
    check.require(runs[-1]["status"] == "cancelled" and runs[-1]["run_id"] == written["run_id"], "runs.jsonl có dòng cancelled cùng run_id")


@pytest.mark.slow
def test_text_runs(check, stub_llm, book, tmp_path):
    """Scenarios 1 to 4, sequentially in the same output directory."""
    pdf = book.pdf
    api_base = stub_llm().url
    tmp_dir = tmp_path
    full_run(check, api_base, pdf, tmp_dir / "full", scan=False)
    print("5c. PDF có lớp chữ không gọi Vision")
    check.require(
        "image_pages" not in json.loads((tmp_dir / "full" / "result.json").read_text(encoding="utf-8")),
        f"result.json của {book.name} không có image_pages",
    )
    api_base = stub_llm(delay=2).url  # so that the work is not over before the signal
    cancel_run(check, api_base, pdf, tmp_dir / "cancel-glossary", "glossary", ["--ignore-cache"])
    cancel_run(
        check,
        api_base,
        pdf,
        tmp_dir / "cancel-translate",
        "translate",
        ["--ignore-cache", "--glossary", str(tmp_dir / "full" / book.out_name("glossary.csv"))],
    )
    print("dịch lại vào thư mục đã có bản dịch tốt rồi hủy")
    cancel_run(check, api_base, pdf, tmp_dir / "full", "glossary", ["--ignore-cache"], result_file="last-run.json")
    kept = json.loads((tmp_dir / "full" / "result.json").read_text(encoding="utf-8"))["status"]
    check.require(kept == "ok", "result.json của lần dịch tốt trước đó vẫn giữ nguyên status ok")


@pytest.mark.slow
@pytest.mark.skipif(sys.platform == "win32", reason="cần SIGTERM (Unix)")
@pytest.mark.parametrize(
    "before",
    [
        "twinlex.pipeline.steps.translate.build_pdf2zh_settings",  # imports pdf2zh_next: right after the glossary stage
        "twinlex.babeldoc_child.install",  # inside the event loop, right before BabelDOC starts
        "twinlex.pipeline.steps.toc.run",  # after BabelDOC
    ],
    ids=["import", "babeldoc", "toc"],
)
def test_cancel_survives_lost_interrupt(check, stub_llm, book, tmp_path, before):
    out, stderr_path = tmp_path / "out", tmp_path / "stderr.txt"
    with stderr_path.open("w") as stderr:
        proc = spawn(
            stub_llm().url,
            book.pdf,
            out,
            ["--ignore-cache"],
            cli=[sys.executable, "-c", LOST_INTERRUPT_CLI, before, "translate"],
            stderr=stderr,
        )
        events = list(read_events(proc))
        code = proc.wait(timeout=30)
    check.require("interrupt lost before" in stderr_path.read_text(encoding="utf-8"), "KeyboardInterrupt đã bị nuốt đúng như kịch bản")
    check(code == 130, f"thoát mã 130 (được {code})")
    check(events[-1]["type"] == "error" and events[-1]["cancelled"], f"sự kiện cuối là lời hủy ({events[-1]['type']})")
    written = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check(written["status"] == "cancelled", f"result.json có status cancelled ({written['status']})")


@pytest.mark.samples
@pytest.mark.slow
def test_scan_full_run(check, stub_llm, sample, tmp_path):
    full_run(check, stub_llm().url, sample("scan/attention-scanned.pdf"), tmp_path / "full", scan=True)


@pytest.mark.samples
@pytest.mark.macos
@pytest.mark.slow
def test_image_runs(check, stub_llm, sample, tmp_path):
    import pymupdf

    slides = sample("slides/opus-effort-levels.pdf")
    bert = sample("bert/bert.pdf")
    api_base = stub_llm().url
    tmp_dir = tmp_path
    print("5a. PDF chỉ có ảnh")
    out = tmp_dir / "image"
    proc = spawn(api_base, slides, out, [], pages=None)
    events = list(read_events(proc))
    check.require(proc.wait() == 0, "thoát mã 0")
    stages = [e["stage"] for e in events if e["type"] == "stage"]
    check.require(stages == ["ocr", "glossary", "translate"], f"thứ tự giai đoạn {stages}")
    for stage in ("ocr", "glossary", "translate"):
        pct = [e["percent"] for e in events if e["type"] == "progress" and e["stage"] == stage]
        check.require(
            bool(pct) and pct == sorted(pct) and pct[-1] == 100.0, f"percent của {stage} không giảm, kết thúc ở 100 ({len(pct)} mẫu)"
        )
    result = events[-1]["result"]
    on_disk = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check.require(
        on_disk["status"] == "ok" and on_disk["image_pages"] == [1, 2, 3] and on_disk["image_mode"] == "auto",
        "result.json có status ok, image_pages [1, 2, 3], image_mode auto",
    )
    check.require(
        "layout_warnings" in on_disk and "vision_s" in on_disk["timing"] and "render_s" in on_disk["timing"],
        "result.json có layout_warnings, vision_s, render_s",
    )
    [mono] = [Path(p) for p in result["outputs"]]
    with pymupdf.open(str(slides)) as src, pymupdf.open(str(mono)) as m:
        check.require(
            len(m) == len(src) and all(abs(m[i].rect.width - src[i].rect.width) < 0.01 for i in range(len(src))),
            "PDF dịch cùng số trang, khổ trang như bản gốc",
        )
        check.require("[VI]" in m[0].get_text(), "mono có lớp chữ dịch tìm kiếm được")

    print("5b. tài liệu trộn: 2 trang BERT rồi 1 slide")
    mixed = tmp_dir / "mixed.pdf"
    with pymupdf.open() as doc, pymupdf.open(str(bert)) as bert_doc, pymupdf.open(str(slides)) as sl:
        doc.insert_pdf(bert_doc, from_page=0, to_page=1)
        doc.insert_pdf(sl, from_page=0, to_page=0)
        doc.save(str(mixed))
    out = tmp_dir / "mixed-out"
    proc = spawn(api_base, mixed, out, [], pages=None)
    events = list(read_events(proc))
    check.require(proc.wait() == 0, "thoát mã 0")
    stages = [e["stage"] for e in events if e["type"] == "stage"]
    check.require(stages[0] == "ocr" and stages[1] == "glossary" and set(stages[2:]) == {"translate"}, f"giai đoạn {stages}")
    pct = [e["percent"] for e in events if e["type"] == "progress" and e["stage"] == "translate"]
    check.require(pct == sorted(pct) and pct[-1] == 100.0, f"percent của translate không giảm qua cả hai đường ({len(pct)} mẫu)")
    on_disk = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check.require(on_disk["status"] == "ok" and on_disk["image_pages"] == [3], "result.json: image_pages [3]")
    mono = Path(next(p for p in on_disk["outputs"] if p.endswith(".vi.mono.pdf")))
    with pymupdf.open(str(mono)) as m:
        check.require(len(m) == 3, "PDF dịch đủ 3 trang theo thứ tự gốc")
        check.require("[VI]" in m[0].get_text() and "[VI]" in m[2].get_text(), "trang 1 do BabelDOC dịch, trang 3 do đường vẽ lại dịch")
    check.require(not list(out.glob("*babeldoc-base*")), "không để lại file nền tạm")

    print("6. hủy ở đường vẽ lại")
    cancel_run(check, api_base, slides, tmp_dir / "cancel-vision", "ocr", ["--ignore-cache"], pages=None)
    cancel_run(
        check, api_base, slides, tmp_dir / "cancel-image", "translate", ["--ignore-cache"], pages=None, delay=0.1
    )  # 3 image pages finish within about 1.5 s after the first progress: send early so the process is still running
