"""Test the choice of OpenRouter's provider (`TWINLEX_PROVIDER_SORT`), without calling a real LLM.

  uv run pytest -q packages/core/tests/test_provider_routing.py

- the known values and an empty one are accepted, an unknown one is refused before the first call, but only for OpenRouter models without a
  self-chosen server (api_base): the others do not use the variable;
- the value reaches the gateway, which puts it in the request (tested in packages/gateway); a request to a self-chosen server has none.
"""

import pytest

from twinlex import gateway
from twinlex.llm import LLM, PROVIDER_SORT_VAR, LLMError

OPENROUTER = "openrouter/deepseek/deepseek-chat"


def test_values(check, monkeypatch):
    for value in ("Latency", "price", "throughput", "default", ""):
        monkeypatch.setenv(PROVIDER_SORT_VAR, value)
        LLM(OPENROUTER)
        check(gateway.environment(OPENROUTER).get(PROVIDER_SORT_VAR) == value, f"{value!r}: nhận và chuyển cho cổng")
    monkeypatch.setenv(PROVIDER_SORT_VAR, "fastest")
    with pytest.raises(LLMError) as caught:
        LLM(OPENROUTER)
    check(PROVIDER_SORT_VAR in str(caught.value), "giá trị lạ báo lỗi, nêu tên biến")
    LLM("openai/gpt-4o")
    LLM(OPENROUTER, api_base="http://127.0.0.1:1/v1")
    check(True, "nhà cung cấp khác và máy chủ tự chọn: không dùng tới biến này")


def test_self_chosen_server_gets_no_routing(check, stub_llm):
    stub = stub_llm(log=True)
    text, _ = LLM(OPENROUTER, qps=0, api_base=stub.url).complete([{"role": "user", "content": "Phần đầu tài liệu: thử"}])
    bodies = stub.requests()
    check(
        bool(text) and len(bodies) == 1 and "provider" not in bodies[0], f"body không có provider ({sorted(bodies[0]) if bodies else None})"
    )
