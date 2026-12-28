"""Test the comparison of numbers between a source paragraph and its translation, and the one retry it causes when the review is off.

uv run pytest -q packages/core/tests/test_number_check.py
"""

import json

import pytest

from twinlex.number_check import missing_numbers
from twinlex.review import BATCH_MARKER, SINGLE_MARKER, ProxyState

SAME = [
    ("en", "It has 4.5 million rows.", "Có 4,5 triệu dòng."),
    ("en", "It has 4.5 million rows.", "Có 4.500.000 dòng."),
    ("en", "About 1,000 pages.", "Khoảng 1.000 trang."),
    ("en", "About 1,000 pages.", "Khoảng một nghìn (1\u00a0000) trang."),
    ("en", "A 36M parameter model.", "Mô hình 36 triệu tham số."),
    ("en", "A 36M parameter model.", "Mô hình 36M tham số."),
    ("en", "It costs $1.5 billion.", "Chi phí 1,5 tỷ đô la."),
    ("en", "It is 10m long.", "Nó dài 10M."),
    ("en", "See [1, 2] and [3,4].", "Xem [1, 2] và [3,4]."),
    ("en", "Version 3.1.4 of Figure 2.", "Phiên bản 3.1.4 của Hình 2."),
    ("en", "We run 2 passes in March.", "Chúng tôi chạy hai lượt trong tháng 3."),
    ("en", "In 2 of five cases.", "Trong 2 trên 5 trường hợp."),
    ("en", "The 1990s saw 90.5% growth.", "Thập niên 90 tăng trưởng 90,5%."),
    ("en", "The {v1} of <style id='2'>GPT</style> is 12.", "{v1} của <style id='2'>GPT</style> là 12."),
    ("en", "LAION-5B is large. LAION-5B is public.", "LAION-5B rất lớn và công khai."),
    ("en", "The 4th layer.", "Lớp thứ tư."),
    ("ja", "約2500万枚の画像", "khoảng 25 triệu ảnh"),
    ("ja", "約1億2000万人", "khoảng 120 triệu người"),
    ("ja", "50億枚のLAION-5B", "5 tỷ ảnh của LAION-5B"),
    ("ja", "この10年の発展", "sự phát triển trong thập kỷ qua"),
    ("ja", "約<style id='1'>6 </style>割", "khoảng 60%"),
    ("ja", "令和５年度", "năm tài khóa 2023"),
    ("ja", "第４版の2,3ページ", "bản thứ 4, trang 2,3"),
]

DIFFERENT = [
    ("en", "It has 4.5 million rows.", "Có 4,5 nghìn dòng.", ["4.5 million"]),
    ("en", "About 1,000 pages.", "Khoảng 100 trang.", ["1,000"]),
    ("en", "Accuracy rose to 92.4.", "Độ chính xác tăng lên 94,2.", ["92.4"]),
    ("en", "Use 12 layers and 12 heads.", "Dùng 12 lớp và nhiều đầu.", ["12"]),
    ("en", "The GPT-3 model has 3 parts.", "Mô hình GPT-3 có nhiều phần.", ["3"]),
    ("ja", "約2500万枚", "khoảng 2500 triệu ảnh", ["2500万"]),
    ("ja", "200万ステップ", "200 nghìn bước", ["200万"]),
    ("ja", "50億枚のLAION-5B", "50 tỷ ảnh của LAION-5B", ["50億"]),
]


@pytest.mark.parametrize(("lang", "source", "output"), SAME)
def test_the_same_value_written_another_way_is_not_reported(lang, source, output):
    assert missing_numbers(source, output, lang) == []


@pytest.mark.parametrize(("lang", "source", "output", "missing"), DIFFERENT)
def test_a_changed_or_lost_number_is_reported(lang, source, output, missing):
    assert missing_numbers(source, output, lang) == missing


class ScriptedLLM:
    model = "scripted"

    def __init__(self, *answers: str):
        self.answers = list(answers)
        self.prompts: list[str] = []

    def complete(self, messages, **_params):
        self.prompts.append(messages[-1]["content"])
        return self.answers.pop(0), {"prompt_tokens": 1, "completion_tokens": 1}


def single(text: str) -> dict:
    return {"messages": [{"role": "user", "content": f"Luật...\n\n{SINGLE_MARKER} {text}"}]}


def batch(*texts: str) -> dict:
    items = json.dumps([{"id": i, "input": t} for i, t in enumerate(texts)])
    return {"messages": [{"role": "user", "content": f"Luật...\n\n{BATCH_MARKER}\n\n{items}"}]}


def content(answer: tuple[int, dict]) -> str:
    return answer[1]["choices"][0]["message"]["content"]


def test_a_paragraph_with_a_wrong_number_is_translated_once_more(check):
    llm = ScriptedLLM("Có 45 dòng.", "Có 4,5 triệu dòng.")
    state = ProxyState(llm, review=False)
    check(content(state.handle(single("It has 4.5 million rows."))) == "Có 4,5 triệu dòng.", "nhận bản mới khi số đã khớp")
    check("4.5 million" in llm.prompts[1], "lượt nhắc nêu số bị sai")
    check(state.stats["number_retries"] == 1 and state.stats["number_fixed"] == 1, f"có đếm ({state.stats})")


def test_the_draft_stays_when_the_retry_is_still_wrong(check):
    llm = ScriptedLLM("Có 45 dòng.", "Có 450 dòng.")
    state = ProxyState(llm, review=False)
    check(content(state.handle(single("It has 4.5 million rows."))) == "Có 45 dòng.", "giữ bản nháp")
    check(len(llm.prompts) == 2 and "number_fixed" not in state.stats, "chỉ thử một lần")


def test_only_the_wrong_paragraphs_of_a_batch_are_sent_again(check):
    draft = json.dumps([{"id": 0, "output": "Có 3 lớp."}, {"id": 1, "output": "Có 80 đầu."}])
    llm = ScriptedLLM(draft, json.dumps([{"id": 1, "output": "Có 8 đầu."}]))
    answer = content(ProxyState(llm, review=False).handle(batch("It has 3 layers.", "It has 8 heads.")))
    check([it["output"] for it in json.loads(answer)] == ["Có 3 lớp.", "Có 8 đầu."], f"ghép bản sửa ({answer})")
    check("3 layers" not in llm.prompts[1], "không gửi lại đoạn đúng")


def test_a_placeholder_fix_is_kept_even_if_no_number_is_at_stake(check):
    llm = ScriptedLLM("Có giá trị.", "Có giá trị {v1}.")
    state = ProxyState(llm, review=False)
    check(content(state.handle(single("The value {v1}."))) == "Có giá trị {v1}.", "nhận bản có lại placeholder")


def test_with_the_review_on_numbers_are_left_to_the_reviewer(check):
    llm = ScriptedLLM("Có 45 dòng.", "Có 45 dòng.")
    state = ProxyState(llm, review=True)
    state.handle(single("It has 4.5 million rows."))
    check("number_retries" not in state.stats, "không dịch lại thêm")
