"""Test the rule that decides whether a text contains a glossary term (packages/core/src/twinlex/term_match.py), on the cases shared with
the app (apps/desktop/src/state/term-match.test.ts), and that the places picking terms or paragraphs follow it.

uv run pytest -q packages/core/tests/test_term_match.py
"""

import json

import pytest

from support.paths import REPO
from twinlex import assist
from twinlex.glossary import reference_block
from twinlex.imagepage.translate import relevant_terms
from twinlex.memory import TranslationMemory
from twinlex.term_match import contains, occurrence, searchable
from twinlex.tocpage.translate import glossary_lines

CASES = json.loads((REPO / "packages" / "contracts" / "fixtures" / "term-match-cases.json").read_text(encoding="utf-8"))["cases"]


@pytest.mark.parametrize("case", CASES, ids=[c["name"] for c in CASES])
def test_shared_cases(case):
    assert occurrence(case["term"], searchable(case["text"])) == case["expected"]
    assert contains(case["text"], [case["term"]]) is (case["expected"] is not None)


def test_memory_drops_only_paragraphs_with_the_term():
    memory = TranslationMemory()
    for key, src in {"af": "Patients with AF", "after": "after surgery", "plan": "planning the work", "none": "nothing here"}.items():
        memory.put(key, src, "x")
    assert memory.keys_matching(["AF", "plan"]) == {"af", "plan"}
    assert memory.count_matching(["AF", "plan"]) == 2
    assert memory.drop_matching(["AF", "plan"]) == 2
    assert set(memory.sources()) == {"after", "none"}
    assert memory.drop_matching([]) == 0


def test_prompts_get_only_the_terms_of_their_text(tmp_path):
    rows = [("AF", "rung nhĩ"), ("model", "mô hình")]
    text = "The models improve after training"
    csv_path = tmp_path / "x.glossary.csv"
    csv_path.write_text("source,target,tgt_lng\n" + "".join(f"{s},{t},vi\n" for s, t in rows), encoding="utf-8")
    (tmp_path / "result.json").write_text(json.dumps({"glossary": str(csv_path)}), encoding="utf-8")
    assert relevant_terms(rows, text) == [("model", "mô hình")]
    assert assist.glossary_terms(tmp_path, text)[0] == [("model", "mô hình")]
    for block in (glossary_lines(csv_path, [text]), reference_block({s.lower(): (s, t) for s, t in rows}, text)):
        assert "- model → mô hình" in block
        assert "AF" not in block
