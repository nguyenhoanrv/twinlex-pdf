"""Test the glossary rows the proxy adds to BabelDOC's requests (`review.with_glossary_terms`): BabelDOC only finds a term that stands on
its own.

uv run pytest -q packages/core/tests/test_request_glossary.py
"""

import json

import pytest

from twinlex.glossary import glossary_terms
from twinlex.review import (
    BATCH_GLOSSARY_RULE,
    BATCH_MARKER,
    GLOSSARY_HEADER,
    OUTPUT_FORMAT,
    SINGLE_MARKER,
    ProxyState,
    with_glossary_terms,
)

TERMS = {"translation model": "mô hình dịch", "AF": "hệ số", "router": "bộ định tuyến"}
TABLE = "## Glossary Tables\n\n### Glossary: book\n\n" + GLOSSARY_HEADER


def batch(*texts: str, rules: str = "", table: str = "") -> str:
    """A batch request as BabelDOC 0.8 writes it; `rules` and `table` are empty when it finds no term."""
    items = json.dumps([{"id": i, "input": text} for i, text in enumerate(texts)], ensure_ascii=False, indent=2)
    return f"Rules.\n\n{rules}{OUTPUT_FORMAT}JSON.\n\n## Hints\n\n\n{table}\n\n{BATCH_MARKER}\n\n{items}"


def test_a_plural_joins_the_rows_babeldoc_found():
    text = "The router picks one of the translation models."
    found = TABLE + "| router | bộ định tuyến |\n"
    wanted = TABLE + "| router | bộ định tuyến |\n| translation model | mô hình dịch |\n"
    assert with_glossary_terms(batch(text, rules=BATCH_GLOSSARY_RULE, table=found), TERMS) == batch(
        text, rules=BATCH_GLOSSARY_RULE, table=wanted
    )


def test_a_batch_without_rows_gets_the_rules_and_the_table():
    """The same rules as in the other batches, otherwise `merge` would keep them apart."""
    wanted = TABLE.replace("book", "run") + "| translation model | mô hình dịch |\n"
    assert with_glossary_terms(batch("Translation models."), TERMS) == batch("Translation models.", rules=BATCH_GLOSSARY_RULE, table=wanted)


@pytest.mark.parametrize("text", ["Long after that, nothing.", "<style id='1'>Plain</style> {v1}"])
def test_a_request_without_terms_stays_as_it_is(text):
    """An abbreviation inside another word is not the term."""
    terms = {**TERMS, "style": "kiểu"}
    assert with_glossary_terms(batch(text), terms) == batch(text)
    single = f"Rules.\n\n\n\n\n\n## Output\n\n{SINGLE_MARKER}\n\n{text}"
    assert with_glossary_terms(single, terms) == single


def test_a_row_babeldoc_wrote_is_not_written_twice():
    request = batch("Routers and a router.", table=TABLE + "| Router | bộ định tuyến |\n")
    assert with_glossary_terms(request, TERMS) == request


def test_a_single_paragraph():
    sent = with_glossary_terms(f"Rules.\n\n\n\n## Context / Hints\n1. x\n\n## Output\n\n{SINGLE_MARKER}\n\nTranslation models.", TERMS)
    assert "| translation model | mô hình dịch |\n\n\n## Context / Hints" in sent and sent.count(GLOSSARY_HEADER) == 1


def test_the_model_and_the_reviewer_get_the_rows_and_the_memory_does_not():
    seen = []

    class Model:
        model = "fake"

        def complete(self, messages, **_params):
            seen.append(messages[-1]["content"])
            return json.dumps([{"id": 0, "output": "Các mô hình dịch."}], ensure_ascii=False), {"prompt_tokens": 1, "completion_tokens": 1}

    state = ProxyState(Model(), glossary_terms=TERMS)
    code, _ = state.handle({"messages": [{"role": "user", "content": batch("Translation models.")}]})
    assert code == 200 and len(seen) == 2 and all("| translation model | mô hình dịch |" in text for text in seen)
    assert list(state.memory.sources().values()) == ["Translation models."]


def test_only_terms_that_fit_in_a_table_row(tmp_path):
    path = tmp_path / "glossary.csv"
    path.write_text("source,target,tgt_lng\nmodel,mô hình|mẫu,vi\na|b,c,vi\nempty,,vi\n機械 翻訳,dịch máy,vi\n", encoding="utf-8")
    assert glossary_terms(path) == {"model": "mô hình mẫu", "機械翻訳": "dịch máy"}
