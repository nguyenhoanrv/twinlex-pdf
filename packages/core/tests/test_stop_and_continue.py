"""Test that running out of money or quota stops the first translation of a document, and that the next run translates only the rest.

  uv run pytest -q packages/core/tests/test_stop_and_continue.py

BabelDOC swallows the error of a request and leaves that paragraph in English, so a run whose provider refuses every further call used to
end as `ok` with half of the document untranslated, and the partial work was deleted. Real runs through the fake LLM server:
  - the provider answers 402 from request N on: the run ends with status `error` and the reason, keeps `.resume.json`, and stops calling;
  - the next run uses another model: paragraphs and glossary of the first run are kept as they are, only the rest is sent;
  - the provider has an outage (503) from request N on: the run ends with status `error` too, and the next one fills the gaps.
"""

import json
import os
import subprocess
import sys
import uuid
from pathlib import Path

import pytest

from support.books import synthetic_book
from support.paths import CORE

EXTRACT_MARKER = "Output ONLY a valid JSON array of objects"
PAGES = "1-3"
QPS = 4


def translate(pdf: Path, out: Path, base: str, model: str, *extra: str) -> tuple[int, list[dict], str]:
    # one BabelDOC batch per call: more calls, so the limit falls in the middle of the translation
    env = {**os.environ, "OPENAI_API_KEY": "stub", "TWINLEX_MERGE_BATCHES": "1"}
    cmd = [sys.executable, "-m", "twinlex.cli", "translate", str(pdf), "--out", str(out), "--progress-json", "--no-review"]
    cmd += ["--pages", PAGES, "--qps", str(QPS), "--model", model, "--api-base", base, "--env-file", os.devnull, *extra]
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env, cwd=CORE, timeout=900)
    return proc.returncode, [json.loads(line) for line in proc.stdout.splitlines() if line.strip()], proc.stderr


def read(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}


@pytest.mark.slow
def test_first_run_stops_and_another_model_translates_the_rest(check, stub_llm, tmp_path):
    book = synthetic_book(tmp_path)
    tag = tmp_path / "tag.txt"
    first_model, second_model = (f"openai/stub-{uuid.uuid4().hex[:8]}" for _ in range(2))  # unknown to BabelDOC's machine-wide cache
    terms = ["router"]

    print("== lần trọn vẹn để biết cần bao nhiêu request")
    whole = stub_llm(log=True, terms=terms)
    code, _, err = translate(book.pdf, tmp_path / "whole", whole.url, first_model, "--ignore-cache")
    check.require(code == 0, f"dịch trọn vẹn xong (mã {code}) {err[-300:] if code else ''}")
    total = len(whole.requests())
    whole_stats = read(tmp_path / "whole" / "result.json")["proxy_stats"]

    print(f"== hết tiền trước {total} request")
    tag.write_text("motlan", encoding="utf-8")
    out = tmp_path / "book-vi"
    limit = total - 3
    broke = stub_llm(log=True, terms=terms, tag_file=tag, fail402_after=limit)
    code, events, err = translate(book.pdf, out, broke.url, first_model, "--ignore-cache")
    result = read(out / "result.json")
    check(code != 0 and result.get("status") == "error", f"dừng với trạng thái lỗi (mã {code}, {result.get('status')})")
    check(events[-1]["type"] == "error" and "402" in events[-1]["message"], f"sự kiện cuối nói lý do ({str(events[-1])[:200]})")
    check(events[-1].get("code") == "billing" and result.get("error_code") == "billing", "sự kiện và result.json có mã lỗi billing")
    refused = len(broke.requests()) - limit
    check(0 < refused <= QPS, f"sau lần từ chối đầu không gọi thêm, chỉ còn các lượt đang bay ({refused})")
    ledger = [json.loads(line) for line in (out / "runs.jsonl").read_text(encoding="utf-8").splitlines()]
    check([line["status"] for line in ledger] == ["error"], "sổ lần chạy ghi error")
    partial = read(out / ".resume.json")
    kept = {k: v["out"] for k, v in partial.get("items", {}).items()}
    check(len(kept) > 0 and partial.get("stopped") == "billing", f"phần dở dang được giữ ({len(kept)} đoạn, {partial.get('stopped')})")

    print("== chạy lại bằng model khác")
    tag.write_text("hailan", encoding="utf-8")
    normal = stub_llm(log=True, terms=terms, tag_file=tag)
    code, _, err = translate(book.pdf, out, normal.url, second_model)
    result = read(out / "result.json")
    check(code == 0 and result.get("status") == "ok", f"chạy lại xong (mã {code}) {err[-300:] if code else ''}")
    items = read(out / "translations.json").get("items", {})
    check(all(items.get(k, {}).get("out") == v for k, v in kept.items()), "các đoạn của lần đầu giữ nguyên")
    stats = result.get("proxy_stats", {})
    check(
        stats.get("resume", 0) >= len(kept) and 0 < stats.get("llm_items", 0) < whole_stats["llm_items"],
        f"chỉ gọi cho phần còn thiếu ({stats.get('llm_items')} đoạn, lần trọn vẹn {whole_stats['llm_items']})",
    )
    texts = ["\n\n".join(str(m["content"]) for m in body["messages"]) for body in normal.requests()]
    check(not any(EXTRACT_MARKER in t for t in texts) and result.get("glossary_reused") is True, "bảng thuật ngữ của lần đầu được dùng lại")
    check(result.get("models") == [first_model, second_model], f"result.json ghi cả hai model ({result.get('models')})")
    check(not (out / ".resume.json").exists(), "xong thì phần dở dang bị xóa")


@pytest.mark.slow
def test_outage_in_the_first_run_is_an_error_and_the_next_run_fills_the_gaps(check, stub_llm, tmp_path):
    book = synthetic_book(tmp_path)
    tag = tmp_path / "tag.txt"
    model = f"openai/stub-{uuid.uuid4().hex[:8]}"
    out = tmp_path / "book-vi"

    whole = stub_llm(log=True)
    code, _, err = translate(book.pdf, tmp_path / "whole", whole.url, model, "--ignore-cache")
    check.require(code == 0, f"dịch trọn vẹn xong (mã {code}) {err[-300:] if code else ''}")
    total = len(whole.requests())

    print("== nhà cung cấp hỏng ở các request cuối")
    tag.write_text("motlan", encoding="utf-8")
    down = stub_llm(log=True, tag_file=tag, fail503_after=total - 2)
    code, events, _ = translate(book.pdf, out, down.url, model, "--ignore-cache")
    result = read(out / "result.json")
    check(code != 0 and result.get("status") == "error", f"còn đoạn chưa dịch thì là lỗi (mã {code}, {result.get('status')})")
    check(
        events[-1]["type"] == "error" and events[-1].get("code") == "network" and result.get("error_code") == "network",
        f"sự kiện cuối và result.json có mã network ({str(events[-1])[:200]})",
    )
    kept = {k: v["out"] for k, v in read(out / ".resume.json").get("items", {}).items()}
    check(len(kept) > 0, f"phần đã dịch được giữ ({len(kept)} đoạn)")

    print("== Dịch tiếp với cùng model")
    tag.write_text("hailan", encoding="utf-8")
    normal = stub_llm(log=True, tag_file=tag)
    code, _, err = translate(book.pdf, out, normal.url, model)
    result = read(out / "result.json")
    check(code == 0 and result.get("status") == "ok", f"dịch tiếp xong (mã {code}) {err[-300:] if code else ''}")
    items = read(out / "translations.json").get("items", {})
    check(all(items.get(k, {}).get("out") == v for k, v in kept.items()), "các đoạn của lần đầu giữ nguyên")
    filled = [v["out"] for k, v in items.items() if k not in kept]
    check(bool(filled) and any("hailan" in v for v in filled), f"các đoạn thiếu được dịch ở lần sau ({len(filled)})")
    check(0 < len(normal.requests()) < total, f"chỉ gọi cho phần còn thiếu ({len(normal.requests())}/{total} request)")
    check(not (out / ".resume.json").exists(), "xong thì phần dở dang bị xóa")
