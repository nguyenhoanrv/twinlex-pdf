"""Test how the core runs the model gateway (`gateway.py`), with the real executable and the fake LLM server.

  uv run pytest -q packages/core/tests/test_gateway.py

- threads calling at the same time share one process; a gateway that died is started again; other keys get another process;
- the gateway's environment names the configured provider variables only, and holds no provider key at all for a self-chosen server;
- no gateway is left when the core exits, ends with `os._exit` (a cancelled translation) or is killed;
- a DeepSeek model that DeepSeek switched off is replaced by its successor, except on a self-chosen server;
- a model of an account that is not signed in is refused before the run, without looking for a key.
"""

import os
import subprocess
import sys
import threading
import time
from unittest import mock

import pytest

from support.paths import CORE
from twinlex import gateway
from twinlex.config import CUSTOM_KEY_VAR, Settings, current_model, redact
from twinlex.llm import LLM


@pytest.fixture(autouse=True)
def _own_gateways():
    gateway.close_all()
    yield
    gateway.close_all()


def alive(pid: int) -> bool:
    if sys.platform == "win32":
        out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}"], capture_output=True, text=True).stdout
        return str(pid) in out
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def gone(pid: int, seconds: float = 10) -> bool:
    deadline = time.monotonic() + seconds
    while alive(pid) and time.monotonic() < deadline:
        time.sleep(0.05)
    return not alive(pid)


def test_one_process_for_all_threads(check, stub_llm):
    stub = stub_llm()
    ready = threading.Barrier(8)
    answers: list[str] = []

    def work() -> None:
        llm = LLM("openai/stub", qps=0, api_base=stub.url)
        ready.wait()
        answers.append(llm.complete([{"role": "user", "content": "Phần đầu tài liệu: thử"}])[0])

    threads = [threading.Thread(target=work) for _ in range(8)]
    for t in threads:
        t.start()
    for t in threads:
        t.join(60)
    check(len(answers) == 8 and len(gateway._running) == 1, f"tám luồng gọi cùng lúc, một tiến trình ({len(gateway._running)})")
    [running] = gateway._running.values()
    check(redact(f"x {running.token} y", patterns=False) == "x *** y" and running.token not in repr(running), "token của cổng bị che")

    running.process.kill()
    running.process.wait()
    text, _ = LLM("openai/stub", qps=0, api_base=stub.url).complete([{"role": "user", "content": "Phần đầu tài liệu: thử"}])
    check(bool(text) and gateway.connect("openai/stub", stub.url).process.pid != running.process.pid, "cổng chết thì lần gọi sau bật lại")


def test_environment_holds_only_what_the_call_needs(check, monkeypatch):
    monkeypatch.setenv("OPENAI_API_KEY", "sk-openai-0123456789")
    monkeypatch.setenv("GROQ_API_KEY", "DIEN-KEY")
    monkeypatch.setenv("MAY_NAY_SECRET", "khong-lien-quan")
    env = gateway.environment("openai/gpt-4o")
    named = env[gateway.NAMED_VARS].split(",")
    check("OPENAI_API_KEY" in named and "GROQ_API_KEY" not in named, f"chỉ gọi tên biến có giá trị thật ({named})")
    check(
        "GROQ_API_KEY" not in env and "MAY_NAY_SECRET" not in env and CUSTOM_KEY_VAR not in env, "bí mật không liên quan không được chuyển"
    )
    first = gateway.connect("openai/gpt-4o")
    check(gateway.connect("groq/x") is first, "cùng bộ key thì dùng chung một cổng")
    monkeypatch.setenv("GROQ_API_KEY", "gsk-0123456789")
    check(gateway.connect("groq/x") is not first, "key đổi thì có cổng mới")

    monkeypatch.setenv(CUSTOM_KEY_VAR, "key-rieng-0123")
    env = gateway.environment("openai/llama", "http://127.0.0.1:1/v1")
    check(env[CUSTOM_KEY_VAR] == "key-rieng-0123" and env[gateway.NAMED_VARS] == "", "máy chủ tự chọn: chỉ có key riêng")
    check("sk-openai-0123456789" not in env.values() and "gsk-0123456789" not in env.values(), "không có key của nhà cung cấp nào")


@pytest.mark.parametrize("ending", ["pass", "os._exit(130)", "time.sleep(60)"], ids=["thoát", "hủy", "bị giết"])
def test_no_gateway_is_left(check, ending):
    code = f"import os, time\nfrom twinlex import gateway\nprint(gateway.connect('openai/x').process.pid, flush=True)\n{ending}\n"
    core = subprocess.Popen([sys.executable, "-c", code], stdout=subprocess.PIPE, text=True, cwd=CORE)
    pid = int(core.stdout.readline())
    if "sleep" in ending:
        check(alive(pid), "cổng đang chạy khi lõi còn sống")
        core.kill()
    core.wait(30)
    core.stdout.close()
    check(gone(pid), f"cổng {pid} thoát theo lõi")


def test_switched_off_model_goes_on_with_its_successor(check, capsys):
    with mock.patch.dict(os.environ, {"DEEPSEEK_API_KEY": "sk-deepseek-0123456789", "TWINLEX_MODEL": "deepseek/deepseek-chat"}):
        s = Settings.from_env()
    check({s.model, s.review_model, s.glossary_model} == {"deepseek/deepseek-flash"}, f"cả ba lượt dùng model thay thế ({s})")
    err = capsys.readouterr().err
    check(err.count("deepseek/deepseek-flash") == 1, f"báo một lần ({err!r})")
    priced = [m for m in gateway.run_command("catalog", "--provider=deepseek")["models"] if m["id"] == s.model]
    check(bool(priced) and priced[0]["price_in"] is not None, "model thay thế có giá trong danh mục")
    check(current_model("deepseek/deepseek-chat", "http://127.0.0.1:1/v1") == "deepseek/deepseek-chat", "máy chủ tự chọn: giữ nguyên tên")
    check(current_model("openrouter/deepseek/deepseek-chat") == "openrouter/deepseek/deepseek-chat", "OpenRouter: giữ nguyên")


def test_account_not_signed_in(check):
    with mock.patch.dict(os.environ, {"ANTHROPIC_API_KEY": "sk-ant-0123456789", "OPENAI_API_KEY": "sk-0123456789"}):
        for model, label in (("claude/claude-sonnet-4-5", "Claude"), ("chatgpt/gpt-5", "ChatGPT")):
            with pytest.raises(RuntimeError) as caught:
                Settings.from_env(model=model)
            check(
                f"chưa đăng nhập {label}" in str(caught.value), f"{label}: báo chưa đăng nhập, không dùng API key đang có ({caught.value})"
            )
