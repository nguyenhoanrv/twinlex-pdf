"""Test how LLM calls handle the gateway's error codes, against a scripted fake gateway (HTTP server in this process), no provider calls.

  uv run pytest -q packages/core/tests/test_llm_retry.py

- `rate_limit` is retried up to 6 times with growing waits (2, 4, 8, 16, 30 s), so a few 429s in a row do not lose a paragraph's
  translation; a longer wait asked for by the provider is respected up to 30 s;
- `network` is still tried 3 times (waiting 2, 4 s) as before; `auth`, `plan_limit`, `billing` and `bad_request` are not retried; an LLM
  created with retries=1 (the check command) does not retry;
- `ask` swallows an error of one request, but not one after which the run cannot go on;
- a plan's usage has no cost; an answer stream that ends without `[DONE]` is an error;
- the calls go straight to 127.0.0.1 although a system proxy is set, and may take longer than the gateway's own limit.

Waits are measured with a fake clock.
"""

import asyncio
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from types import SimpleNamespace

import pytest

import twinlex.llm as llm_mod
from twinlex import gateway
from twinlex.llm import LLM, LLMError

STATUS = {"auth": 401, "plan_limit": 402, "billing": 402, "rate_limit": 429, "network": 502, "bad_request": 400}
API_USAGE = {"prompt_tokens": 3, "completion_tokens": 2, "cost": 0.25, "billing": "api"}
PLAN_USAGE = {**API_USAGE, "cost": None, "billing": "plan"}


def error(code: str, retry_after: float | None = None) -> dict:
    return {"error": {"code": code, "type": code, "message": f"lỗi thử {code}", "retry_after": retry_after, "upstream_status": None}}


class FakeGateway:
    """Answers with the `errors` in turn, then with "xin chào". `lines` replaces the SSE lines of a streamed answer."""

    def __init__(self):
        self.errors: list[dict] = []
        self.usage = API_USAGE
        self.lines: list[str] | None = None
        self.requests: list[tuple[str, dict]] = []
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                fake.requests.append((self.headers.get("Authorization", ""), body))
                if fake.errors:
                    failure = fake.errors.pop(0)
                    return self.answer(STATUS[failure["error"]["code"]], json.dumps(failure))
                if body.get("stream"):
                    chunk = {"choices": [{"index": 0, "delta": {"content": "xin chào"}, "finish_reason": None}]}
                    end = ["data: " + json.dumps({"choices": [], "usage": fake.usage}), "data: [DONE]"]
                    lines = fake.lines if fake.lines is not None else end
                    return self.answer(200, "\n\n".join(["data: " + json.dumps(chunk), *lines]) + "\n\n")
                message = {"role": "assistant", "content": "xin chào"}
                return self.answer(200, json.dumps({"choices": [{"index": 0, "message": message}], "usage": fake.usage}))

            def answer(self, status: int, text: str) -> None:
                data = text.encode()
                self.send_response(status)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, fmt, *args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.base_url = f"http://127.0.0.1:{self.server.server_address[1]}"
        self.token = "token-thu"


@pytest.fixture
def fake(monkeypatch):
    server = FakeGateway()
    monkeypatch.setattr(gateway, "connect", lambda model, api_base=None: server)
    yield server
    server.server.shutdown()
    server.server.server_close()


@pytest.fixture
def waits(monkeypatch) -> list[float]:
    """Fake clock: records the waits instead of sleeping."""
    recorded: list[float] = []
    monkeypatch.setattr(llm_mod, "time", SimpleNamespace(sleep=recorded.append, monotonic=time.monotonic))
    return recorded


def ask(fake: FakeGateway, waits: list[float], errors: list[dict], retries: int = 3) -> tuple[str | None, list[float], int]:
    """Call complete with the errors `errors` on the first calls in turn, then answer. Returns (text or None, the waits, call count)."""
    waits.clear()
    fake.requests.clear()
    fake.errors = list(errors)
    llm = LLM("openai/stub", qps=0, retries=retries)
    try:
        return llm.complete([{"role": "user", "content": "thử"}])[0], list(waits), len(fake.requests)
    except LLMError:
        return None, list(waits), len(fake.requests)


async def collect(llm: LLM) -> list[dict]:
    return [part async for part in llm.astream([{"role": "user", "content": "thử"}], max_tokens=5)]


def test_retry_on_429(check, fake, waits):
    text, w, n = ask(fake, waits, [error("rate_limit")] * 4)
    check(text == "xin chào" and n == 5, f"bốn lần 429 liền nhau rồi trả lời được ({n} lần gọi)")
    check(w == [2, 4, 8, 16], f"chờ tăng dần giữa các lần thử ({w})")
    text, w, n = ask(fake, waits, [error("rate_limit")] * 10)
    check(text is None and n == 6 and w == [2, 4, 8, 16, 30], f"quá 6 lần thì báo lỗi, chờ tối đa 30 s mỗi lần ({n} lần gọi, {w})")
    text, w, n = ask(fake, waits, [error("rate_limit")], retries=1)
    check(text is None and n == 1 and w == [], "retries=1 (lệnh check): không thử lại")
    text, w, n = ask(fake, waits, [error("rate_limit", 7), error("rate_limit", 1), error("rate_limit", 90)])
    check(text == "xin chào" and w == [7, 4, 30], f"nhà cung cấp hẹn lâu hơn thì chờ theo, tối đa 30 s ({w})")


def test_other_errors_keep_old_retry(check, fake, waits):
    text, w, n = ask(fake, waits, [error("network")] * 5)
    check(text is None and n == 3 and w == [2, 4], f"lỗi mạng: 3 lần, chờ 2 và 4 s ({n} lần gọi, {w})")
    for code in ("auth", "plan_limit", "billing", "bad_request"):
        text, w, n = ask(fake, waits, [error(code)])
        check(text is None and n == 1 and w == [], f"{code}: không thử lại")
    text, w, n = ask(fake, waits, [])
    check(text == "xin chào" and w == [], "không có lỗi: không chờ")


def test_ask_raises_only_errors_that_stop_the_run(check, fake, waits):
    llm = LLM("openai/stub", qps=0)
    fake.errors = [error("bad_request")]
    check(llm.ask("thử") == "" and llm.failed_calls == 1, "lỗi của riêng một câu hỏi: bỏ qua, có đếm")
    for code in ("auth", "plan_limit", "billing"):
        fake.errors = [error(code)]
        with pytest.raises(LLMError) as caught:
            llm.ask("thử")
        check(caught.value.code == code and f"HTTP {STATUS[code]}" in str(caught.value), f"{code}: không bị nuốt ({caught.value})")
    check(llm.failed_calls == 1, "lỗi dừng hẳn không tính là câu hỏi bị bỏ qua")


def test_missing_gateway_stops_the_run(check, monkeypatch, tmp_path):
    monkeypatch.setenv(gateway.PATH_VAR, str(tmp_path / "khong-co"))
    with pytest.raises(LLMError) as caught:
        LLM("openai/stub", qps=0).ask("thử")
    check(caught.value.code == "gateway" and gateway.PATH_VAR in str(caught.value), f"báo rõ thiếu file cổng ({caught.value})")


def test_usage_of_key_and_plan(check, fake, waits):
    llm = LLM("openai/stub", qps=0)
    llm.ask("một")
    llm.ask("hai")
    want = {"prompt_tokens": 6, "completion_tokens": 4, "calls": 2, "cost_usd": 0.5, "billing": "api"}
    check(llm.usage_report() == want, f"API key: cộng token và tiền ({llm.usage_report()})")
    fake.usage = PLAN_USAGE
    llm = LLM("claude/stub", qps=0)
    llm.ask("một")
    report = llm.usage_report()
    check(report["cost_usd"] is None and report["billing"] == "plan" and report["calls"] == 1, f"gói: không có tiền, ghi plan ({report})")
    parts = asyncio.run(collect(llm))
    check(parts[-1]["usage"] == {"prompt_tokens": 3, "completion_tokens": 2, "cost_usd": None, "billing": "plan"}, "stream cũng vậy")


def test_stream(check, fake):
    llm = LLM("openai/stub", qps=0)
    parts = asyncio.run(collect(llm))
    check(parts[0] == {"delta": "xin chào"} and parts[-1]["usage"]["cost_usd"] == 0.25, f"chữ rồi usage ({parts})")
    auth, body = fake.requests[-1]
    check(auth == "Bearer token-thu" and body["stream"] is True and body["max_tokens"] == 5, "gửi token của cổng và các tham số")
    fake.lines = []
    with pytest.raises(LLMError) as caught:
        asyncio.run(collect(llm))
    check(caught.value.code == "network", "đứt mà không có [DONE]: là lỗi, không phải câu trả lời ngắn")
    fake.lines = ["data: " + json.dumps(error("plan_limit"))]
    with pytest.raises(LLMError) as caught:
        asyncio.run(collect(llm))
    check(caught.value.code == "plan_limit", "lỗi đến giữa stream giữ nguyên mã")


def test_calls_bypass_the_system_proxy_and_wait_long_enough(check, fake, waits, monkeypatch):
    for name in ("HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy"):
        monkeypatch.setenv(name, "http://127.0.0.1:1")
    for name in ("NO_PROXY", "no_proxy"):
        monkeypatch.delenv(name, raising=False)
    check(ask(fake, waits, [])[0] == "xin chào", "complete không đi qua proxy")
    check(asyncio.run(collect(LLM("openai/stub", qps=0)))[0] == {"delta": "xin chào"}, "astream không đi qua proxy")
    check(llm_mod._timeout().read > 600, f"chờ đọc lâu hơn 600 s ({llm_mod._timeout().read})")
    monkeypatch.setenv(gateway.TIMEOUT_VAR, "5000")
    check(llm_mod._timeout().read > 5000, "giới hạn của cổng tăng thì lõi cũng chờ lâu hơn")
