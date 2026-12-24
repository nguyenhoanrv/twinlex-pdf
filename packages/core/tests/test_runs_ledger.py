"""Test the runs ledger, live cost, the per-run review log and resuming after a cancel, through a fake LLM server (no API spend).

  uv run pytest -q packages/core/tests/test_runs_ledger.py

Three stubs: normal (with log), returning 401 after a few requests (mid-run error), 1 s slow per request (time to cancel). On a test book
translated in steps (synthetic, and BERT when samples/ is present):
  - every stage and progress event has cost_usd, non-decreasing, the last event before done equals result.cost_usd (plain translation,
    full rebuild, append, per-page rebuild);
  - runs.jsonl has exactly one line per run (ok, error, cancelled), matching run_id, cost and usage of result.json or last-run.json; it is
    never rewritten;
  - result.json has run_id and run_ids: a plain translation resets them, append and rebuild add to them; title, title_vi from page 1;
  - review.jsonl: every line has run_id; rebuilds (full and per page) and appends add to the old log; a plain translation drops the old
    version's lines only once it finishes, and a plain re-translation that fails midway leaves result.json and review.jsonl of the good
    translation intact;
  - an append that fails or is cancelled midway leaves every file of the good translation intact and no temporary directory;
  - cancel an append midway then run again with the same fingerprint: finished paragraphs and glossary blocks do not call the LLM again
    (they come from the partial state, the run handles as many paragraphs as one full run, no glossary extraction request), the partial
    state is deleted when done.
"""

import json
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest

from support.paths import CORE
from test_append import leftovers, snapshot
from twinlex import edits, parmap

EXTRACT_MARKER = "Output ONLY a valid JSON array of objects"


def command(pdf: Path, api_base: str, out: Path, *extra: str) -> list[str]:
    return [
        sys.executable,
        "-m",
        "twinlex.cli",
        "translate",
        str(pdf),
        "--out",
        str(out),
        "--progress-json",
        "--model",
        "openai/stub",
        "--api-base",
        api_base,
        "--env-file",
        os.devnull,
        *extra,
    ]


def stub_env() -> dict:
    return {**os.environ, "OPENAI_API_KEY": "stub"}


def ledger(out: Path) -> list[dict]:
    path = out / "runs.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []


def result_of(out: Path, name: str = "result.json") -> dict:
    return json.loads((out / name).read_text(encoding="utf-8"))


def review_lines(out: Path) -> list[dict]:
    path = out / "review.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []


def stub_requests(log: Path) -> list[str]:
    if not log.is_file():
        return []
    out = []
    for line in log.read_text(encoding="utf-8").splitlines():
        rec = json.loads(line)
        if rec.get("event") == "request":
            out.append("\n\n".join(str(m.get("content", "")) for m in rec["body"].get("messages", [])))
    return out


def override_on(out: Path, page: int, items: dict) -> dict:
    rec = next(
        r
        for r in parmap.read_map(out)["paragraphs"]
        if r["page"] == page
        and r["kind"] == "body"
        and "{v" not in r["src_raw"]
        and "<style" not in r["src_raw"]
        and r["dst_raw"].startswith("[VI]")
        and not any(c.isdigit() for c in r["src_raw"])
    )
    items = {
        **items,
        rec["id"]: {
            "source_key": rec["source_key"],
            "src_text": rec["src_text"],
            "translation": rec["dst_raw"].replace("[VI]", "[SUA]", 1),
        },
    }
    (out / edits.OVERRIDES_FILE).write_text(json.dumps({"version": 1, "items": items}, ensure_ascii=False), encoding="utf-8")
    return items


@pytest.mark.slow
def test_book_ledger(check, stub_llm, book, tmp_path):
    normal, failing, slow = stub_llm(log=True), stub_llm(fail401_after=3), stub_llm(delay=1)
    log, tmp, pdf = normal.log, tmp_path, book.pdf

    def run(out: Path, *extra: str, api_base: str = normal.url) -> tuple[int, list[dict], str]:
        proc = subprocess.run(command(pdf, api_base, out, *extra), capture_output=True, text=True, env=stub_env(), cwd=CORE, timeout=900)
        return proc.returncode, [json.loads(line) for line in proc.stdout.splitlines() if line.strip()], proc.stderr

    def check_costs(label: str, events: list[dict], result: dict) -> None:
        ticks = [e for e in events if e["type"] in ("stage", "progress")]
        costs = [e.get("cost_usd", "thiếu") for e in ticks]
        check(
            bool(ticks) and all(isinstance(c, (int, float)) for c in costs),
            f"[{label}] mọi sự kiện stage/progress ({len(ticks)}) có cost_usd là số",
        )
        check(costs == sorted(costs), f"[{label}] cost_usd không giảm")
        check(
            events[-1]["type"] == "done" and costs[-1] == result["cost_usd"] == events[-1]["result"]["cost_usd"],
            f"[{label}] sự kiện cuối trước done bằng result.cost_usd ({costs[-1]} / {result['cost_usd']})",
        )

    def check_ledger_line(label: str, out: Path, kind: str, status: str, result: dict, count: int) -> dict:
        lines = ledger(out)
        last = lines[-1] if lines else {}
        check(len(lines) == count, f"[{label}] runs.jsonl có {count} dòng ({len(lines)})")
        check(
            last.get("kind") == kind and last.get("status") == status and last.get("run_id") == result.get("run_id"),
            f"[{label}] dòng cuối: {kind}, {status}, cùng run_id với result ({last.get('kind')}, {last.get('status')})",
        )
        check(
            last.get("cost_usd") == result.get("cost_usd") and last.get("usage") == result.get("usage"),
            f"[{label}] tiền và usage của dòng khớp result ({last.get('cost_usd')} / {result.get('cost_usd')})",
        )
        return last

    out = tmp / f"{book.stem}-vi"
    print("== dịch thường trang 1-2 (có soát)")
    code, events, err = run(out, "--pages", "1-2", "--ignore-cache")
    check(code == 0, f"dịch xong (mã {code}) {err[-300:] if code else ''}")
    res = result_of(out)
    check_costs("dịch", events, res)
    check(res["cost_usd"] > 0, f"lần dịch có tốn tiền ({res['cost_usd']})")
    a = check_ledger_line("dịch", out, "translate", "ok", res, 1)
    check(
        a.get("pages") == "1-2"
        and a.get("page_count") == 2
        and a.get("chars", 0) > 1000
        and a.get("model") == "openai/stub"
        and a.get("review_model") == "openai/stub",
        f"dòng có trang, số chữ, model ({a.get('pages')}, {a.get('chars')})",
    )
    check(
        a.get("reviewed_items", 0) > 0
        and a["reviewed_items"] == res["proxy_stats"]["reviewed_items"]
        and a["changed_items"] == res["proxy_stats"]["changed_items"],
        f"reviewed_items, changed_items khớp proxy_stats ({a.get('reviewed_items')})",
    )
    check(
        a["timing"].get("translate_s") is not None and a["timing"].get("map_s") is not None and "ocr_s" in a["timing"],
        "timing có bước dịch và bản đồ",
    )
    check(res["run_ids"] == [res["run_id"]], "dịch thường: run_ids chỉ có lần này")
    lines = review_lines(out)
    check(
        bool(lines) and all(line.get("run_id") == res["run_id"] for line in lines),
        f"review.jsonl: {len(lines)} dòng đều mang run_id của lần dịch",
    )
    recs = parmap.read_map(out)["paragraphs"]
    check(
        all("layout_label" in r for r in recs) and any(r["layout_label"] == "title" and r["page"] == 1 for r in recs),
        "paragraphs.json: mọi đoạn có layout_label, trang 1 có đoạn title",
    )
    check(
        book.title in (res.get("title") or "") and (res.get("title_vi") or "").startswith("[VI]"),
        f"title và title_vi từ đoạn tên bài ({res.get('title')!r}, {res.get('title_vi')!r})",
    )
    check(not (out / ".resume.json").exists(), "lần chạy xong không để lại phần dở dang")
    ids = [res["run_id"]]
    review_a = review_lines(out)

    print("== dựng lại cả bản (sửa một đoạn trang 1)")
    overrides = override_on(out, 1, {})
    code, events, err = run(out, "--rebuild", "--no-review")
    check(code == 0, f"dựng lại xong (mã {code}) {err[-300:] if code else ''}")
    res = result_of(out)
    check(res.get("rebuild") is True and "rebuilt_pages" not in res, "đi đường dựng lại cả bản")
    check_costs("dựng lại cả bản", events, res)
    check_ledger_line("dựng lại cả bản", out, "rebuild", "ok", res, 2)
    ids.append(res["run_id"])
    check(res["run_ids"] == ids, f"dựng lại nối run_ids ({res['run_ids']})")
    check(review_lines(out)[: len(review_a)] == review_a, "review.jsonl của lần dịch còn nguyên (nối, không thay)")

    print("== dịch thêm trang 3-4 (có soát)")
    before = review_lines(out)
    code, events, err = run(out, "--append", "--pages", "3-4")
    check(code == 0, f"dịch thêm xong (mã {code}) {err[-300:] if code else ''}")
    res = result_of(out)
    check_costs("dịch thêm", events, res)
    check(any(e["type"] == "progress" and "Ghép" in e.get("message", "") for e in events), "có sự kiện ghép trang sau lần chạy bên trong")
    b = check_ledger_line("dịch thêm", out, "append", "ok", res, 3)
    check(b.get("pages") == "3-4" and b.get("page_count") == 2, f"dòng dịch thêm ghi đúng các trang mới ({b.get('pages')})")
    ids.append(res["run_id"])
    check(res["run_ids"] == ids, f"dịch thêm nối run_ids ({res['run_ids']})")
    now = review_lines(out)
    check(
        now[: len(before)] == before and len(now) > len(before) and all(line["run_id"] == res["run_id"] for line in now[len(before) :]),
        "review.jsonl: log cũ giữ, dòng mới mang run_id của lần dịch thêm",
    )
    check(book.title in (res.get("title") or ""), "dịch thêm không có trang 1 vẫn giữ title từ bản đồ đã gộp")

    print("== dựng lại theo trang (sửa một đoạn trang 4)")
    override_on(out, 4, overrides)
    before = review_lines(out)
    code, events, err = run(out, "--rebuild", "--no-review")
    check(code == 0, f"dựng lại theo trang xong (mã {code}) {err[-300:] if code else ''}")
    res = result_of(out)
    check(bool(res.get("rebuilt_pages")), f"đi đường dựng lại theo trang ({res.get('rebuilt_pages')})")
    check_costs("dựng lại theo trang", events, res)
    check_ledger_line("dựng lại theo trang", out, "rebuild", "ok", res, 4)
    ids.append(res["run_id"])
    check(res["run_ids"] == ids and review_lines(out)[: len(before)] == before, "dựng lại theo trang nối run_ids, giữ review.jsonl")
    check(book.title in (res.get("title") or ""), "title còn sau khi dựng lại theo trang")
    files = snapshot(out)

    print("== dịch thêm hỏng giữa chừng (stub trả 401 sau 3 request)")
    code, events, err = run(out, "--append", "--pages", "5-6", api_base=failing.url)
    failed = result_of(out, "last-run.json")
    check(
        code != 0 and snapshot(out) == files and not leftovers(out),
        f"dịch thêm hỏng: mọi file cũ còn nguyên, không còn thư mục tạm (mã {code}, {leftovers(out)})",
    )
    e = check_ledger_line("lỗi", out, "append", "error", failed, 5)
    check(
        e.get("usage", {}).get("glossary", {}).get("calls", 0) > 0 and (e.get("cost_usd") or 0) > 0,
        f"lần lỗi vẫn ghi số tiền đã tốn ({e.get('cost_usd')})",
    )

    print("== tham chiếu: dịch thêm 5-6 trọn vẹn trên bản sao")
    ref_out = tmp / f"{book.stem}-vi-ref"
    shutil.copytree(out, ref_out)
    n0 = len(stub_requests(log))
    code, events, err = run(ref_out, "--append", "--pages", "5-6", "--no-review")
    check(code == 0, f"bản sao dịch thêm xong (mã {code}) {err[-200:] if code else ''}")
    ref = result_of(ref_out)
    ref_extract = sum(EXTRACT_MARKER in r for r in stub_requests(log)[n0:])
    check(
        ref["proxy_stats"]["llm_items"] > 0 and ref_extract > 0,
        f"lần trọn vẹn gọi LLM cho {ref['proxy_stats']['llm_items']} đoạn và {ref_extract} khối thuật ngữ",
    )

    print("== hủy giữa lúc dịch thêm 5-6 (stub chậm, qps 1) rồi chạy lại")
    proc = subprocess.Popen(
        command(pdf, slow.url, out, "--append", "--pages", "5-6", "--no-review", "--qps", "1"),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=stub_env(),
        cwd=CORE,
    )
    partial = out / ".resume.json"
    deadline = time.monotonic() + 300
    saved: dict = {}
    while time.monotonic() < deadline and proc.poll() is None:
        try:
            saved = json.loads(partial.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            saved = {}
        if saved.get("items") and saved.get("fingerprint", {}).get("review") is False:
            break
        time.sleep(0.2)
    proc.send_signal(signal.SIGTERM)
    code = proc.wait(timeout=60)
    check(code == 130, f"hủy thoát mã 130 (mã {code})")
    cancelled = result_of(out, "last-run.json")
    c = check_ledger_line("hủy", out, "append", "cancelled", cancelled, 6)
    check((c.get("cost_usd") or 0) > 0, f"lần hủy ghi số tiền đã tốn ({c.get('cost_usd')})")
    saved = json.loads(partial.read_text(encoding="utf-8")) if partial.is_file() else {}
    done = len(saved.get("items", {}))
    check(
        done > 0 and bool(saved.get("chunks")) and saved.get("summary"),
        f"phần dở dang giữ {done} đoạn, {len(saved.get('chunks', {}))} khối thuật ngữ và tóm tắt",
    )
    check(snapshot(out) == files and not leftovers(out), f"hủy: mọi file cũ còn nguyên, không còn thư mục tạm ({leftovers(out)})")

    n0 = len(stub_requests(log))
    code, events, err = run(out, "--append", "--pages", "5-6", "--no-review")
    check(code == 0, f"chạy lại xong (mã {code}) {err[-300:] if code else ''}")
    res = result_of(out)
    stats = res["proxy_stats"]
    extract = sum(EXTRACT_MARKER in r for r in stub_requests(log)[n0:])
    # A paragraph that occurs twice is answered from memory when its first copy is done, else it goes to the LLM too: which one happens
    # depends on timing, so compare the paragraphs handled in total, not the LLM's share alone.
    handled = {name: st["llm_items"] + st["memory"] + st["resume"] for name, st in (("resumed", stats), ("full", ref["proxy_stats"]))}
    check(
        stats["resume"] >= done and stats["llm_items"] < ref["proxy_stats"]["llm_items"],
        f"đoạn đã xong không gọi LLM lại: {stats['resume']} lượt dùng lại của {done} đoạn, {stats['llm_items']} đoạn gọi LLM "
        f"(lần trọn vẹn {ref['proxy_stats']['llm_items']})",
    )
    check(handled["resumed"] == handled["full"], f"không sót đoạn nào so với lần trọn vẹn ({handled})")
    check(extract == 0, f"không rút lại khối thuật ngữ nào ({extract} request rút, lần trọn vẹn {ref_extract})")
    check(not partial.exists(), "chạy xong thì phần dở dang bị xóa")
    check(
        res["pages"] == "1-6" and [s["pages"] for s in res["segments"]] == ["1-2", "3-4", "5-6"] and "first_run" in res,
        f"dịch thêm sau hai lần dựng lại: pages 1-6, ba segments ({res['pages']}, {[s['pages'] for s in res['segments']]})",
    )
    check_costs("dịch tiếp", events, res)
    check_ledger_line("dịch tiếp", out, "append", "ok", res, 7)
    ids.append(res["run_id"])
    check(res["run_ids"] == ids, "run_ids không có lần lỗi và lần hủy")

    print("== dịch thường lại trang 1-6: xóa nhật ký soát cũ, đặt lại run_ids")
    prefix = (out / "runs.jsonl").read_text(encoding="utf-8")
    code, events, err = run(out, "--pages", "1-6", "--ignore-cache")
    check(code == 0, f"dịch lại xong (mã {code}) {err[-300:] if code else ''}")
    res = result_of(out)
    check_costs("dịch lại", events, res)
    check_ledger_line("dịch lại", out, "translate", "ok", res, 8)
    check((out / "runs.jsonl").read_text(encoding="utf-8").startswith(prefix), "runs.jsonl chỉ được nối, các dòng cũ giữ nguyên")
    lines = review_lines(out)
    check(
        bool(lines) and all(line["run_id"] == res["run_id"] for line in lines),
        f"review.jsonl chỉ còn dòng của lần dịch thường mới ({len(lines)} dòng)",
    )
    check(res["run_ids"] == [res["run_id"]], "dịch thường đặt lại run_ids")

    print("== dịch thường lại hỏng giữa chừng (stub trả 401 sau 3 request): bản dịch tốt giữ nhật ký soát")
    good, review_good = result_of(out), review_lines(out)
    code, events, err = run(out, "--pages", "1-6", "--ignore-cache", api_base=failing.url)
    check(code != 0 and result_of(out) == good, f"dịch lại hỏng, result.json cũ còn nguyên (mã {code})")
    check_ledger_line("dịch lại hỏng", out, "translate", "error", result_of(out, "last-run.json"), 9)
    kept = review_lines(out)
    check(
        bool(review_good)
        and kept[: len(review_good)] == review_good
        and all(line["run_id"] != good["run_id"] for line in kept[len(review_good) :]),
        f"review.jsonl của bản dịch tốt còn nguyên ({len(review_good)} dòng), dòng thêm (nếu có) không mang run_id của nó",
    )
