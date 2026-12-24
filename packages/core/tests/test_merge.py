"""Merging batch requests that wait together into one LLM call: each request gets its own paragraphs back, whatever the model does."""

import json
import threading

import pytest

from twinlex import merge
from twinlex.llm import LLMError
from twinlex.review import BATCH_MARKER, GLOSSARY_HEADER, ProxyState, sources_of_batch

RULES = "Bạn là biên dịch viên.\n\n## Style\n- Fluent.\n\n"


def request(texts: list[str], rows: str = "", hint: str = "Attention", rules: str = RULES) -> list[dict]:
    head = f"{rules}{merge.HINTS_TITLE}\n1. First title in full text: {hint}\n\n\n"
    if rows:
        head += f"{merge.TABLES_TITLE}\n\n### Glossary: run\n\n{GLOSSARY_HEADER}{rows}\n\n"
    items = [{"id": i, "input": t, "layout_label": "text"} for i, t in enumerate(texts)]
    return [{"role": "user", "content": f"{head}{BATCH_MARKER}\n\n{json.dumps(items, ensure_ascii=False, indent=2)}"}]


class Model:
    """Answers "VI <source>" for every paragraph except the sources in `skip` when they come with other batches."""

    def __init__(self, skip: tuple[str, ...] = (), error: Exception | None = None):
        self.calls: list[str] = []
        self.skip, self.error, self.lock = skip, error, threading.Lock()

    def __call__(self, messages: list[dict], req: dict, text: str) -> merge.Answer:
        with self.lock:
            self.calls.append(text)
        if self.error:
            raise self.error
        sources = sources_of_batch(text)
        alone = len(sources) <= 2
        out = [{"id": int(i), "output": f"VI {s}"} for i, s in sources.items() if alone or s not in self.skip]
        return json.dumps(out, ensure_ascii=False), "kept", {"prompt_tokens": 1, "completion_tokens": 1}


def submit_together(model: Model, requests: list[list[dict]], parallel: int = 4, max_requests: int = 3) -> list:
    merger = merge.BatchMerger(model, parallel, max_requests)
    results: list = [None] * len(requests)
    ready = threading.Barrier(len(requests))

    def work(i: int) -> None:
        ready.wait()
        try:
            results[i] = json.loads(merger.submit(requests[i], {"temperature": 0}, requests[i][0]["content"])[0])
        except LLMError as e:
            results[i] = e

    threads = [threading.Thread(target=work, args=(i,)) for i in range(len(requests))]
    for t in threads:
        t.start()
    for t in threads:
        t.join(10)
        assert not t.is_alive(), "a request never got its answer"
    return results


@pytest.fixture(autouse=True)
def wide_window(monkeypatch):
    monkeypatch.setattr(merge, "WINDOW_S", 1.0)  # a busy machine may start the threads late; a full group does not wait


def test_requests_waiting_together_share_one_call_and_get_their_own_paragraphs():
    model = Model()
    batches = [["a0", "a1"], ["b0"], ["c0", "c1"]]
    rows = ["| model | mô hình |\n", "| layer | tầng |\n| model | mô hình |\n", ""]
    results = submit_together(model, [request(b, r) for b, r in zip(batches, rows, strict=True)])
    assert results == [[{"id": i, "output": f"VI {s}"} for i, s in enumerate(b)] for b in batches]
    [sent] = model.calls
    assert sent.count("## Style") == 1 and sent.count("First title in full text") == 1
    assert sent.count("| model | mô hình |") == 1 and sent.count("| layer | tầng |") == 1


def test_batch_missing_from_the_merged_answer_is_sent_again_alone():
    model = Model(skip=("b1",))
    results = submit_together(model, [request(["a0", "a1"]), request(["b0", "b1"]), request(["c0"])])
    assert [r["output"] for r in results[1]] == ["VI b0", "VI b1"]
    assert [r["output"] for r in results[0]] == ["VI a0", "VI a1"] and [r["output"] for r in results[2]] == ["VI c0"]
    assert len(model.calls) == 2


def test_provider_error_reaches_every_waiting_request():
    results = submit_together(Model(error=LLMError("hết tiền")), [request(["a"]), request(["b"]), request(["c"])])
    assert [str(r) for r in results] == ["hết tiền"] * 3


def test_other_rules_or_too_much_text_are_not_merged(monkeypatch):
    monkeypatch.setattr(merge, "WINDOW_S", 0.05)
    model = Model()
    submit_together(model, [request(["a"]), request(["b"], rules="Luật khác.\n\n")])
    assert len(model.calls) == 2
    model = Model()
    submit_together(model, [request(["a" * 3000]), request(["b" * 3000])])
    assert len(model.calls) == 2


def test_merging_can_be_turned_off():
    model = Model()
    results = submit_together(model, [request(["a"]), request(["b"])], max_requests=1)
    assert [r[0]["output"] for r in results] == ["VI a", "VI b"] and len(model.calls) == 2


def test_lone_request_is_sent_unchanged(monkeypatch):
    monkeypatch.setattr(merge, "WINDOW_S", 0.01)
    model = Model()
    alone = request(["a", "b"], "| model | mô hình |\n")
    submit_together(model, [alone])
    assert model.calls == [alone[0]["content"]]
    job = merge._parse(alone, {}, "")
    assert job is not None and merge.merge_messages([job])[0] == alone  # and the merged form follows the same layout


def test_proxy_remembers_each_paragraph_of_a_merged_call():
    class DraftLLM:
        model = "m"

        def __init__(self):
            self.calls = 0

        def complete(self, messages, **_):
            self.calls += 1
            sources = sources_of_batch(messages[0]["content"])
            return json.dumps([{"id": int(i), "output": f"VI {s}"} for i, s in sources.items()]), {
                "prompt_tokens": 1,
                "completion_tokens": 1,
            }

    llm = DraftLLM()
    state = ProxyState(llm, review=False)  # pyright: ignore[reportArgumentType] - a stand-in with the one method the proxy calls
    state.merger = merge.BatchMerger(state.translate_batch, 2, 3)
    answers: dict[str, dict] = {}
    threads = [
        threading.Thread(target=lambda s=s: answers.update({s: state.handle({"messages": request([s])})[1]})) for s in ("x", "y", "z")
    ]
    for t in threads:
        t.start()
    for t in threads:
        t.join(10)
    assert {s: json.loads(a["choices"][0]["message"]["content"])[0]["output"] for s, a in answers.items()} == {s: f"VI {s}" for s in "xyz"}
    assert llm.calls == 1 and len(state.memory) == 3 and state.stats["llm_items"] == 3
