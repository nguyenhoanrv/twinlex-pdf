"""Test that an answer cut at the model's length limit is never used as a translation.

  uv run pytest -q packages/core/tests/test_truncated_answers.py

A cut answer looks like a finished one except for `finish_reason: "length"`. It must not reach BabelDOC, the translation memory or the
unfinished run, and a paragraph that always comes back cut must not keep the document from ever being finished.
"""

import json
import os
import subprocess
import sys
import threading
import uuid
from types import SimpleNamespace

import pytest

from support.books import synthetic_book
from support.paths import CORE
from twinlex.cli import check_connection
from twinlex.imagepage.translate import PageTranslator
from twinlex.llm import LLM, LLMError
from twinlex.merge import BatchMerger
from twinlex.review import BATCH_MARKER, SINGLE_MARKER, ProxyState

USAGE = {"prompt_tokens": 1, "completion_tokens": 1}


def cut() -> LLMError:
    return LLMError("câu trả lời bị cắt (truncated)", "truncated")


class ScriptedLLM:
    """Gives the answers in turn; an exception in the list is raised."""

    model = "scripted"

    def __init__(self, *answers: str | Exception):
        self.answers = list(answers)
        self.calls = 0

    def complete(self, messages, **_params):
        self.calls += 1
        answer = self.answers.pop(0)
        if isinstance(answer, Exception):
            raise answer
        return answer, USAGE


def single(text: str) -> dict:
    return {"model": "x", "messages": [{"role": "user", "content": f"Luật...\n\n{SINGLE_MARKER} {text}"}]}


def batch(*texts: str) -> dict:
    items = json.dumps([{"id": i, "input": t, "layout_label": "text"} for i, t in enumerate(texts)])
    return {"model": "x", "messages": [{"role": "user", "content": f"Luật...\n\n{BATCH_MARKER}\n\n{items}"}]}


@pytest.fixture
def cut_answers(monkeypatch):
    """Every call through the gateway comes back cut."""
    answer = {"choices": [{"message": {"content": "Một nửa câu"}, "finish_reason": "length"}], "usage": USAGE}
    monkeypatch.setattr(LLM, "_request", lambda self, messages, **params: {})
    monkeypatch.setattr(LLM, "_post", lambda self, request: answer)


def test_a_cut_answer_is_an_error_and_still_counted(check, cut_answers):
    llm = LLM("openai/stub", qps=0)
    with pytest.raises(LLMError) as caught:
        llm.complete([{"role": "user", "content": "x"}])
    check(caught.value.code == "truncated", f"mã lỗi truncated ({caught.value.code})")
    check(llm.usage["calls"] == 1 and llm.usage["completion_tokens"] == 1, "token của câu bị cắt vẫn được tính")
    check(llm.ask("x") == "" and llm.failed_calls == 1, "lượt rút thuật ngữ bỏ câu bị cắt, không lưu")


def test_connection_check_accepts_a_cut_answer(check, cut_answers, tmp_path, monkeypatch):
    env = tmp_path / ".env"
    env.write_text("OPENAI_API_KEY=stub\n", encoding="utf-8")
    monkeypatch.setenv("OPENAI_API_KEY", "stub")
    report = check_connection(env, "openai/stub")
    check(report["ok"] is True, f"kiểm tra kết nối với một token vẫn thành công ({report['error']})")


def test_cut_paragraph_is_not_remembered_and_does_not_fail_the_run(check):
    state = ProxyState(ScriptedLLM("Câu trọn vẹn.", cut()), review=False)
    state.handle(single("A whole one."))
    status, payload = state.handle(single("A very long one."))
    check(status == 422 and payload["error"]["type"] == "truncated", f"trả mã không bị client gọi lại ({status})")
    check(list(state.memory.sources().values()) == ["A whole one."], "câu bị cắt không vào bộ nhớ dịch")
    check(state.failure() is None, "tài liệu vẫn hoàn thành được dù một đoạn luôn bị cắt")
    check(state.stats["truncated"] == 1, "có đếm câu bị cắt")


def test_a_run_where_every_answer_is_cut_fails(check):
    state = ProxyState(ScriptedLLM(cut()), review=False)
    state.handle(single("A very long one."))
    check(state.failure() is not None and state.failure().code == "truncated", "không đoạn nào dịch được thì là lỗi")


def test_cut_review_keeps_the_draft(check):
    state = ProxyState(ScriptedLLM("Bản nháp đầy đủ.", cut()), review=True)
    status, payload = state.handle(single("A sentence."))
    check(status == 200 and payload["choices"][0]["message"]["content"] == "Bản nháp đầy đủ.", "lượt soát bị cắt thì giữ bản nháp")


def test_cut_merged_call_is_sent_again_batch_by_batch(check):
    sizes = []

    def translate(messages, req, text):
        items = json.loads(text.split(BATCH_MARKER, 1)[1])
        sizes.append(len(items))
        if len(items) > 1:
            raise cut()
        return json.dumps([{"id": items[0]["id"], "output": "[VI]"}]), "passthrough", USAGE

    merger = BatchMerger(translate, parallel=1, max_requests=2)
    results: list = []

    def submit(text):
        req = batch(text)
        results.append(merger.submit(req["messages"], req, req["messages"][0]["content"]))

    threads = [threading.Thread(target=submit, args=(t,)) for t in ("One.", "Two.")]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(10)
    check(len(results) == 2, f"cả hai lô đều được trả lời ({len(results)}, các lượt gọi {sizes})")


def test_image_page_keeps_cut_blocks_in_the_source(check):
    llm = ScriptedLLM(cut(), cut())
    translator = PageTranslator(ProxyState(llm, review=False), None, log=lambda *_: None)
    block = SimpleNamespace(id=1, label="text", text="Hello there", marked="Hello there", translate=True)
    result = translator.translate_page(0, 1, [block])
    check(result.missing == [1] and result.outputs[1] == "Hello there", "trang không hỏng, khối giữ nguyên văn")


@pytest.mark.slow
def test_cut_paragraphs_stay_in_the_source_in_a_real_run(check, stub_llm, tmp_path):
    book = synthetic_book(tmp_path)
    mark = "belong apart"  # in some of the paragraphs of pages 3-4
    stub = stub_llm(log=True, truncate=mark)
    out = tmp_path / "out"
    cmd = [sys.executable, "-m", "twinlex.cli", "translate", str(book.pdf), "--out", str(out), "--no-review", "--ignore-cache"]
    cmd += ["--pages", "3-4", "--model", f"openai/stub-{uuid.uuid4().hex[:8]}", "--api-base", stub.url, "--env-file", os.devnull]
    proc = subprocess.run(cmd, capture_output=True, text=True, env={**os.environ, "OPENAI_API_KEY": "stub"}, cwd=CORE, timeout=900)
    check.require(proc.returncode == 0, f"dịch xong (mã {proc.returncode}) {proc.stderr[-500:]}")
    result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check(result["status"] == "ok" and result["proxy_stats"].get("truncated", 0) > 0, f"ok, có đếm câu bị cắt ({result['proxy_stats']})")
    memory = json.loads((out / "translations.json").read_text(encoding="utf-8"))["items"]
    cut_ones = [v for v in memory.values() if mark in v["src"]]
    check(not cut_ones, f"không câu bị cắt nào trong bộ nhớ dịch ({[v['out'][:60] for v in cut_ones]})")
    check(any(v["out"].startswith("[VI]") for v in memory.values()), "các đoạn khác vẫn được dịch")
