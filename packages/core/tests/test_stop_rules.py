"""Test the rules around an error that ends the run (`llm.stops_run`), without BabelDOC. The real runs are in test_stop_and_continue.py.

  uv run pytest -q packages/core/tests/test_stop_rules.py

- partial work of a run that ran out of quota or money, or lost its key or sign-in, is taken over with other models, and so is work that
  several models have done already; after a cancel or another error only with the same;
- a paragraph whose request failed and that got no answer later makes the run fail; one that did, or that the provider refused for its
  content, does not;
- a failed retranslation leaves the PDF of the good translation as it was;
- after the first such error, in the draft or in the review pass, the proxy calls no model again and answers a status that is not retried;
- an error of one request does not stop the others;
- an answer of the glossary pass that comes after such an error reports no progress: the error is the last event of the run;
- the translate step ends with the first error even when the translation itself never finishes.
"""

import asyncio
import json
import threading

import pytest

from twinlex.glossary import GlossaryJob
from twinlex.llm import LLMError
from twinlex.pipeline.steps.translate import run_until_stopped
from twinlex.resume import ResumeStore
from twinlex.review import BATCH_MARKER, ProxyState

MODELS = {"model": "openai/a", "review_model": None, "glossary_model": "openai/a"}
OTHER = {"model": "claude/b", "review_model": "claude/b", "glossary_model": "claude/b"}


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
        return answer, {"prompt_tokens": 1, "completion_tokens": 1}


def request(text: str) -> dict:
    items = json.dumps([{"id": 1, "input": text, "layout_label": "text"}])
    return {"model": "x", "messages": [{"role": "user", "content": f"Luật...\n\n{BATCH_MARKER}\n\n{items}"}]}


def stopped_store(home, stop: str | None) -> ResumeStore:
    store = ResumeStore(home, {"pdf": "p", **MODELS})
    store.open()
    store.put("k1", "One.", "Một.")
    store.put_chunk("chunk", [("router", "bộ định tuyến")])
    if stop:
        store.stop(stop)
    store.save(force=True)
    return store


@pytest.mark.parametrize("code", ["plan_limit", "billing", "auth", "network", "rate_limit"])
def test_other_models_go_on_after_such_a_stop(check, tmp_path, code):
    stopped_store(tmp_path, code)
    store = ResumeStore(tmp_path, {"pdf": "p", **OTHER})
    check(store.open() == 1 and store.chunk("chunk") == [("router", "bộ định tuyến")], "giữ đoạn đã dịch và thuật ngữ đã rút")
    check(store.all_models() == ["openai/a", "claude/b"], f"ghi mọi model đã dùng ({store.all_models()})")
    store.put("k2", "Two.", "Hai.")
    store.save(force=True)

    again = ResumeStore(tmp_path, {"pdf": "p", **OTHER})
    check(again.open() == 2 and again.earlier_models == ["openai/a"], "chạy lại lần nữa vẫn nhớ model của lần đầu")


def test_what_is_not_taken_over(check, tmp_path):
    for name, stop, fingerprint in (
        ("hủy rồi đổi model", None, {"pdf": "p", **OTHER}),
        ("hết hạn mức nhưng PDF khác", "plan_limit", {"pdf": "q", **OTHER}),
    ):
        stopped_store(tmp_path, stop)
        store = ResumeStore(tmp_path, fingerprint)
        check(store.open() == 0 and store.earlier_models == [] and not store.path.exists(), f"{name}: bỏ phần dở dang")
    stopped_store(tmp_path, None)
    check(ResumeStore(tmp_path, {"pdf": "p", **MODELS}).open() == 1, "hủy rồi chạy lại cùng model: giữ")


def test_work_of_several_models_survives_another_change(check, tmp_path):
    stopped_store(tmp_path, "plan_limit")
    second = ResumeStore(tmp_path, {"pdf": "p", **OTHER})
    second.open()
    second.put("k2", "Two.", "Hai.")
    second.save(force=True)  # the user cancelled: no reason is recorded

    first_again = ResumeStore(tmp_path, {"pdf": "p", **MODELS})
    check(first_again.open() == 2, f"quay lại model đầu vẫn còn cả hai đoạn ({len(first_again)})")
    check(first_again.all_models() == ["claude/b", "openai/a"], f"model của lần chạy này đứng cuối ({first_again.all_models()})")
    first_again.save(force=True)
    third = ResumeStore(tmp_path, {"pdf": "p", "model": "gemini/c", "review_model": "gemini/r", "glossary_model": "gemini/c"})
    check(third.open() == 2 and third.all_models()[-1] == "gemini/c", f"model thứ ba cũng dịch tiếp được ({third.all_models()})")
    check(ResumeStore(tmp_path, {"pdf": "q", **MODELS}).open() == 0, "PDF khác thì vẫn bỏ")


@pytest.mark.parametrize("code", ["auth", "plan_limit", "billing", "gateway"])
def test_proxy_stops_after_the_first_error(check, code):
    first = LLMError("hết", code)
    llm = ScriptedLLM(first)
    told = []
    state = ProxyState(llm, review=False)
    state.on_stop = lambda: told.append(1)
    statuses = [state.handle(request(f"Paragraph number {i} of the text."))[0] for i in range(3)]
    check(statuses == [402] * 3 and llm.calls == 1, f"một lần gọi, các request sau bị từ chối ngay ({statuses}, {llm.calls})")
    check(state.stop_error is first and told == [1], "giữ lỗi đầu tiên và báo dừng đúng một lần")


def test_stop_in_the_review_pass(check):
    draft = ScriptedLLM(json.dumps([{"id": 1, "output": "Đoạn một của bài."}]))
    review = ScriptedLLM(LLMError("hết hạn mức", "plan_limit"))
    state = ProxyState(draft, review, review=True)
    status, _ = state.handle(request("Paragraph one of the text."))
    check(status == 402 and state.stop_error is not None, f"hết hạn mức ở lượt soát cũng dừng ({status})")


def test_error_of_one_request_does_not_stop(check):
    llm = ScriptedLLM(*[LLMError("mất mạng", "network")] * 3, *[json.dumps([{"id": 1, "output": "Đoạn hai."}])] * 3)
    state = ProxyState(llm, review=False)
    status, _ = state.handle(request("Paragraph one of the text."))
    check(status == 502 and state.stop_error is None, f"lỗi mạng: chỉ request đó hỏng ({status})")


def test_connection_test_of_pdf2zh_next_is_not_sent_to_a_model_that_answers(check):
    hello = {"model": "x", "messages": [{"role": "user", "content": "You are a machine translation engine. Translate: Hello"}]}
    for works, answered, calls in ((False, False, 1), (True, False, 0), (False, True, 0)):
        llm = ScriptedLLM("Xin chào")
        state = ProxyState(llm, review=False)
        state.model_works, state.answered = works, answered
        status, _ = state.handle(hello)
        check(status == 200 and llm.calls == calls, f"lượt 0 đã gọi được: {works}, proxy đã gọi được: {answered} -> {llm.calls} lần gọi")


def test_translate_step_is_interrupted(check):
    state = ProxyState(ScriptedLLM(LLMError("hết", "billing")), review=False)
    cleaned = []

    async def translation() -> dict:
        try:
            await asyncio.to_thread(state.handle, request("Paragraph one of the text."))
            await asyncio.sleep(60)
        finally:
            cleaned.append(1)
        return {}

    with pytest.raises(LLMError) as caught:
        run_until_stopped(state, translation())
    check(caught.value.code == "billing" and cleaned == [1] and state.on_stop is None, "ngắt ngay, có dọn dẹp, ném lỗi đầu tiên")

    async def broken() -> dict:
        raise ValueError("lỗi khác")

    with pytest.raises(ValueError):
        run_until_stopped(ProxyState(ScriptedLLM(), review=False), broken())


def answer_of(text: str) -> str:
    return json.dumps([{"id": 1, "output": text}])


ONE, TWO = "Paragraph one of the text.", "Paragraph two of the text."


@pytest.mark.parametrize("code", ["network", "rate_limit", "internal"])
def test_paragraph_without_an_answer_fails_the_run(check, code):
    state = ProxyState(ScriptedLLM(answer_of("Đoạn một."), LLMError("hỏng", code)), review=False)
    state.handle(request(ONE))
    check(state.failure() is None, "chưa có lỗi thì không có gì để báo")
    state.handle(request(TWO))
    failure = state.failure()
    check(failure is not None and failure.code == code and "1 đoạn" in str(failure), f"báo số đoạn thiếu và mã lỗi ({failure})")


def test_failure_that_a_later_request_repaired_does_not_count(check):
    state = ProxyState(ScriptedLLM(LLMError("mất mạng", "network"), answer_of("Đoạn một.")), review=False)
    check([state.handle(request(ONE))[0] for _ in range(2)] == [502, 200], "BabelDOC hỏi lại thì được trả lời")
    check(state.failure() is None and state.stats["errors"] == 1, "đoạn đã có bản dịch: không tính là thiếu")


def test_refused_content_keeps_the_original_text(check):
    refused = LLMError("flagged", "bad_request")
    state = ProxyState(ScriptedLLM(answer_of("Đoạn một."), refused), review=False)
    state.handle(request(ONE))
    state.handle(request(TWO))
    check(state.failure() is None, "nhà cung cấp từ chối nội dung một đoạn: giữ nguyên văn như trước, tài liệu vẫn xong")
    nothing = ProxyState(ScriptedLLM(refused, refused), review=False)
    nothing.handle(request(ONE))
    nothing.handle(request(TWO))
    failure = nothing.failure()
    check(failure is not None and failure.code == "bad_request", f"không dịch được đoạn nào (ví dụ sai tên model): là lỗi ({failure})")


def test_contents_page_without_an_answer_fails_the_run(check):
    from twinlex.tocpage.translate import _translate_items

    state = ProxyState(ScriptedLLM(LLMError("mất mạng", "network")), review=False)
    check(_translate_items(state, None, "", ["Introduction"]) is None, "trang mục lục không có câu trả lời")
    failure = state.failure()
    check(failure is not None and failure.code == "network", f"cũng tính là thiếu ({failure})")


@pytest.mark.parametrize("good", [True, False], ids=["dịch lại xong", "dịch lại lỗi"])
def test_failed_retranslation_keeps_the_good_pdf(check, tmp_path, monkeypatch, good):
    from twinlex.config import Settings
    from twinlex.events import Progress
    from twinlex.pipeline import orchestrator
    from twinlex.pipeline.context import TranslateOptions

    out = tmp_path / "book-vi"
    out.mkdir()
    translated = out / "book.vi.mono.pdf"
    translated.write_bytes(b"old")
    (out / "result.json").write_text(
        json.dumps({"status": "ok", "finished_at": "2026-12-01T09:00:00+07:00", "outputs": [str(translated)]}), encoding="utf-8"
    )

    def steps(ctx):
        translated.write_bytes(b"new")
        if not good:
            raise LLMError("hỏng", "network")

    monkeypatch.setattr(orchestrator, "translate_steps", steps)
    try:
        orchestrator._run(tmp_path / "book.pdf", Settings(model="openai/a"), TranslateOptions(out_dir=out), Progress())
    except LLMError:
        check(not good, "lỗi được ném ra")
    check(translated.read_bytes() == (b"new" if good else b"old"), "lỗi thì trả lại PDF của bản dịch tốt, xong thì dùng bản mới")
    status = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check(status["status"] == "ok" and (out / "last-run.json").exists() is not good, "result.json vẫn mô tả bản dịch đang có")
    check(sorted(p.name for p in out.glob("*.pdf")) + [p.name for p in out.glob(".*.pdf")] == [translated.name], "không để lại bản sao")


def test_a_late_answer_reports_no_progress_after_the_glossary_pass_stopped(check, tmp_path):
    release, reported = threading.Event(), []

    class OneFails:
        def ask(self, prompt: str) -> str:
            if "khối hỏng" in prompt:
                raise LLMError("hết tiền", "billing")
            release.wait(10)
            return "[]"

    job = GlossaryJob(tmp_path / "a.pdf", tmp_path / "a.csv", OneFails(), progress=lambda *done: reported.append(done))  # type: ignore[arg-type]
    before = set(threading.enumerate())
    with pytest.raises(LLMError):
        job._extract_all(["khối hỏng", "khối chậm"], {}, "", "")
    release.set()
    for thread in set(threading.enumerate()) - before:
        thread.join(10)
    check(reported == [], f"không có sự kiện tiến độ sau lỗi ({reported})")
