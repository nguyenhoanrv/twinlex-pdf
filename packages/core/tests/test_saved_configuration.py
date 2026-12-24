"""Test that the configuration saved by the versions before the model gateway still works as it is.

  uv run pytest -q packages/core/tests/test_saved_configuration.py

Those versions offered seven providers and a self-chosen server, and wrote the files below. Each file goes through the code of the `check`
command with the real gateway; support/https_front.py plays the providers' hosts, so nothing leaves the machine.
"""

import json
import os
from unittest import mock

import pytest

from support.https_front import HttpsFront
from twinlex import gateway
from twinlex.cli import check_connection

KEY = "saved-key-0123456789"
# (default model of the old settings screen, key variable, host the gateway has to call, whether the fake server speaks that API)
SAVED = [
    ("openrouter/deepseek/deepseek-chat", "OPENROUTER_API_KEY", "openrouter.ai", True),
    ("openai/gpt-4o-mini", "OPENAI_API_KEY", "api.openai.com", False),
    ("anthropic/claude-haiku-4-5", "ANTHROPIC_API_KEY", "api.anthropic.com", False),
    ("gemini/gemini-2.5-flash", "GEMINI_API_KEY", "generativelanguage.googleapis.com", False),
    ("deepseek/deepseek-chat", "DEEPSEEK_API_KEY", "api.deepseek.com", True),
    ("groq/openai/gpt-oss-20b", "GROQ_API_KEY", "api.groq.com", True),
    ("mistral/mistral-small-latest", "MISTRAL_API_KEY", "api.mistral.ai", True),
]


@pytest.fixture(autouse=True)
def _own_gateways():
    gateway.close_all()
    yield
    gateway.close_all()


def report_of(path, model: str, variables: dict) -> dict:
    with mock.patch.dict(os.environ, variables):
        return check_connection(path, model)


@pytest.mark.parametrize(("model", "key_var", "host", "speaks"), SAVED, ids=[m.split("/")[0] for m, *_ in SAVED])
def test_provider_with_its_key(check, stub_llm, tmp_path, model, key_var, host, speaks):
    path = tmp_path / "saved.txt"
    path.write_text(f"{key_var}={KEY}\n", encoding="utf-8")
    stub = stub_llm(log=True)
    with HttpsFront(stub.port, [host], tmp_path) as front:
        report = report_of(path, model, front.variables)
    check(set(front.hosts) == {host}, f"{model}: gọi đúng nhà cung cấp ({front.hosts})")
    if speaks:
        check(report["ok"] is True, f"kiểm kết nối đạt ({report})")
        check(stub.auths() == [f"Bearer {KEY}"], f"gửi đúng key đã lưu ({stub.auths()})")
    check(KEY not in json.dumps(report), "báo cáo không có key")


@pytest.mark.parametrize("model", ["openai/llama3.2", "other/llama3.2"], ids=["tên cũ", "tên mới"])
@pytest.mark.parametrize("key", ["", "custom-key-0123456789"], ids=["không key", "có key"])
def test_self_chosen_server(check, stub_llm, tmp_path, model, key):
    stub = stub_llm(log=True)
    path = tmp_path / "saved.txt"
    path.write_text(f"OPENAI_API_KEY={KEY}\nTWINLEX_API_BASE={stub.url}\nTWINLEX_CUSTOM_API_KEY={key}\n", encoding="utf-8")
    report = report_of(path, model, {})
    check(report["ok"] is True, f"kiểm kết nối đạt ({report})")
    check([r["model"] for r in stub.requests()] == ["llama3.2"], f"máy chủ nhận tên model của nó ({stub.requests()})")
    check(stub.auths() == [f"Bearer {key or 'no-key'}"], f"chỉ gửi key riêng ({stub.auths()})")
