"""Test that running out of money or quota stops the first translation of a document, and that the next run translates only the rest.

  uv run pytest -q packages/core/tests/test_stop_and_continue.py

BabelDOC swallows the error of a request and leaves that paragraph in English, so a run whose provider refuses every further call used to
end as `ok` with half of the document untranslated, and the partial work was deleted. Real runs through the fake LLM server:
  - the provider answers 402 from request N on: the run ends with status `error` and the reason, keeps `.resume.json`, and stops calling;
  - the next run uses another model: paragraphs and glossary of the first run are kept as they are, only the rest is sent;
  - the same in pass 0, where the first paid calls are;
  - a translation that is there and an unfinished run over more pages: what the unfinished run paid for wins over the older translation;
  - a translation that is there and another table of terms: the paragraphs with its terms are translated again;
  - the provider has an outage (503) from request N on: the run ends with status `error` too, and the next one fills the gaps.
"""

import json
import os
import subprocess
import uuid
from pathlib import Path

import pytest

from support.books import synthetic_book
from support.paths import CLI, CORE

EXTRACT_MARKER = "Output ONLY a valid JSON array of objects"
PAGES = "1-3"
QPS = 4


def translate(pdf: Path, out: Path, base: str, model: str, *extra: str, pages: str = PAGES) -> tuple[int, list[dict], str]:
    # one BabelDOC batch per call: more calls, so the limit falls in the middle of the translation
    env = {**os.environ, "OPENAI_API_KEY": "stub", "TWINLEX_MERGE_BATCHES": "1"}
    cmd = [*CLI, "translate", str(pdf), "--out", str(out), "--progress-json", "--no-review"]
    cmd += ["--pages", pages, "--qps", str(QPS), "--model", model, "--api-base", base, "--env-file", os.devnull, *extra]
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


@pytest.mark.slow
def test_stop_in_the_glossary_pass_says_why_and_another_model_may_go_on(check, stub_llm, tmp_path):
    book, out = synthetic_book(tmp_path), tmp_path / "book-vi"
    broke = stub_llm(log=True, terms=["router"], fail402_after=2)
    code, events, _ = translate(book.pdf, out, broke.url, f"openai/stub-{uuid.uuid4().hex[:8]}", "--ignore-cache")
    result = read(out / "result.json")
    check(code != 0 and events[-1].get("code") == "billing" and result.get("error_code") == "billing", f"có mã lỗi billing ({events[-1]})")
    check(read(out / ".resume.json").get("stopped") == "billing", "phần dở dang cho phép đổi model")


@pytest.mark.slow
def test_paid_work_of_an_unfinished_run_wins_over_the_older_translation(check, stub_llm, tmp_path):
    book, out, tag = synthetic_book(tmp_path), tmp_path / "book-vi", tmp_path / "tag.txt"
    model, terms = f"openai/stub-{uuid.uuid4().hex[:8]}", ["router"]
    tag.write_text("motlan", encoding="utf-8")
    code, _, err = translate(book.pdf, out, stub_llm(terms=terms, tag_file=tag).url, model, "--ignore-cache", pages="1-2")
    check.require(code == 0, f"bản dịch đầu xong (mã {code}) {err[-300:] if code else ''}")

    tag.write_text("hailan", encoding="utf-8")
    whole = stub_llm(log=True, terms=terms, tag_file=tag)
    code, _, _ = translate(book.pdf, tmp_path / "whole", whole.url, model, "--ignore-cache")
    broke = stub_llm(terms=terms, tag_file=tag, fail402_after=len(whole.requests()) - 2)
    code, _, _ = translate(book.pdf, out, broke.url, model, "--ignore-cache")
    kept = {k: v["out"] for k, v in read(out / ".resume.json").get("items", {}).items()}
    old = read(out / "translations.json")["items"]
    redone = [k for k, v in kept.items() if k in old and old[k]["out"] != v]
    check.require(code != 0 and bool(redone), f"dở dang, có đoạn đã dịch lại ({len(redone)}/{len(kept)})")

    tag.write_text("balan", encoding="utf-8")
    code, _, err = translate(book.pdf, out, stub_llm(terms=terms, tag_file=tag).url, model)
    check(code == 0, f"dịch tiếp xong (mã {code}) {err[-300:] if code else ''}")
    items = read(out / "translations.json")["items"]
    lost = [k for k, v in kept.items() if items.get(k, {}).get("out") != v]
    check(not lost, f"mọi đoạn đã trả tiền ở lần dở dang được giữ (mất {len(lost)}/{len(kept)})")


@pytest.mark.slow
def test_another_table_of_terms_is_used_although_it_is_older_than_the_translation(check, stub_llm, tmp_path):
    book, out, tag = synthetic_book(tmp_path), tmp_path / "book-vi", tmp_path / "tag.txt"
    model, table = f"openai/stub-{uuid.uuid4().hex[:8]}", tmp_path / "terms.csv"
    table.write_text("source,target,tgt_lng\nrouter,bộ chọn đường,vi\n", encoding="utf-8")
    tag.write_text("motlan", encoding="utf-8")
    code, _, err = translate(book.pdf, out, stub_llm(terms=["router"], tag_file=tag).url, model)
    check.require(code == 0, f"bản dịch đầu xong (mã {code}) {err[-300:] if code else ''}")
    tag.write_text("hailan", encoding="utf-8")
    code, _, err = translate(book.pdf, out, stub_llm(tag_file=tag).url, model, "--glossary", str(table))
    check(code == 0, f"dịch lại với bảng khác xong (mã {code}) {err[-300:] if code else ''}")
    items = read(out / "translations.json")["items"].values()
    with_term = [item["out"] for item in items if "router" in item["src"].lower()]
    check(bool(with_term) and all("hailan" in text for text in with_term), f"đoạn có thuật ngữ được dịch lại ({len(with_term)})")
