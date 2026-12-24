"""Test `twinlex catalog --provider ID --live` against fake servers, never the network.

uv run pytest -q packages/core/tests/test_catalog_live.py

- a self-chosen endpoint ("other"): models come from `{base_url}/models`; only `TWINLEX_CUSTOM_API_KEY` is sent, never an
  `OPENAI_API_KEY` of the same env file; no key means no Authorization header;
- the result matches the contract; models the price table does not know carry null prices, embedding models are kept and labelled;
- errors: a missing key or base URL, a base URL without `/v1`, a server that answers 401 with the key, one that does not speak the
  OpenAI model-list format, one that is not there: exit code 1 with a clear message, and the key never reaches stdout or stderr.

The command turns every `CatalogError` into exit code 1 and a line on stderr; two error cases start the real command to check
that, the others look at the error itself.
"""

import json
import os
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest import mock

import pytest

from support.paths import CORE
from twinlex import catalog
from twinlex.contracts.model_catalog import ModelCatalog

CUSTOM = "custom-key-LIVETEST-0123456789"
OPENAI = "sk-openai-CANARY-0123456789abcdef"


def config_file(tmp: Path, *lines: str) -> Path:
    path = tmp / f"live-config-{len(list(tmp.glob('live-config-*')))}.txt"  # one file per call: a test may need several
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def run_live(provider: str, config: Path | None, *args: str) -> subprocess.CompletedProcess:
    clean = {k: v for k, v in os.environ.items() if not k.endswith("_API_KEY") and not k.startswith(("TWINLEX_", "LITELLM_"))}
    cmd = [sys.executable, "-m", "twinlex.cli", "catalog", "--provider", provider, "--live", *args]
    if config is not None:
        cmd += ["--env-file", str(config)]
    return subprocess.run(cmd, capture_output=True, text=True, env=clean, cwd=CORE, timeout=180)


def live_error(provider: str, base_url: str | None = None, **env: str) -> str:
    with mock.patch.dict(os.environ, env), pytest.raises(catalog.CatalogError) as caught:
        catalog.build(provider, live=True, base_url=base_url)
    return str(caught.value)


class Fixed(BaseHTTPRequestHandler):
    """Answers every GET with a fixed status and body (set on the server object)."""

    def do_GET(self):
        status, body = self.server.reply  # type: ignore[attr-defined]
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, fmt, *args):
        pass


def fixed_server(status: int, body) -> tuple[ThreadingHTTPServer, str]:
    server = ThreadingHTTPServer(("127.0.0.1", 0), Fixed)
    server.reply = (status, body)  # type: ignore[attr-defined]
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}"


def test_other_lists_models_with_only_its_own_key(check, stub_llm, tmp_path):
    stub = stub_llm(log=True, models=["llama3.2", "openai/qwen2.5", "nomic-embed-text"])
    config = config_file(tmp_path, f"OPENAI_API_KEY={OPENAI}", f"TWINLEX_CUSTOM_API_KEY={CUSTOM}")
    proc = run_live("other", config, "--base-url", stub.url)
    lines = [ln for ln in proc.stdout.splitlines() if ln.strip()]
    check(proc.returncode == 0 and len(lines) == 1, f"một dòng JSON, mã 0 ({proc.returncode}, {proc.stderr[:200]})")
    out = json.loads(lines[0])
    ModelCatalog.model_validate(out)
    models = {m["id"]: m for m in out["models"]}
    check(out["source"] == "live" and out["provider"] == "other", "nguồn live")
    check(
        set(models) == {"openai/llama3.2", "openai/qwen2.5", "openai/nomic-embed-text"},
        f"tên chuẩn hóa thành openai/<tên> ({sorted(models)})",
    )
    check(
        models["openai/nomic-embed-text"]["chat"] is False and models["openai/llama3.2"]["chat"] is None,
        "embedding gắn nhãn không dịch được, model lạ chưa biết",
    )
    check(models["openai/llama3.2"]["price_in"] is None, "model không có trong bảng giá: giá null")
    check(stub.gets() == ["/v1/models"], f"gọi đúng {{base}}/models ({stub.gets()})")
    check(stub.auths() == [f"Bearer {CUSTOM}"], "chỉ gửi key riêng của 'Khác'")
    check(
        OPENAI not in "".join(stub.auths()) + proc.stdout + proc.stderr and CUSTOM not in proc.stdout + proc.stderr,
        "key không lọt vào header khác, stdout hay stderr",
    )


def test_other_without_key_sends_no_authorization(check, stub_llm, tmp_path):
    stub = stub_llm(log=True)
    config = config_file(tmp_path, f"OPENAI_API_KEY={OPENAI}", "TWINLEX_CUSTOM_API_KEY=")
    proc = run_live("other", config, "--base-url", stub.url)
    check(
        proc.returncode == 0 and stub.auths() == [""], f"không key: không có header Authorization, key OpenAI không bị gửi ({stub.auths()})"
    )


def test_command_reports_errors_without_the_key(check, tmp_path):
    config = config_file(tmp_path, f"OPENAI_API_KEY={OPENAI}", f"TWINLEX_CUSTOM_API_KEY={CUSTOM}")
    proc = run_live("anthropic", config_file(tmp_path, "TWINLEX_CUSTOM_API_KEY=x"))
    check(
        proc.returncode == 1 and "ANTHROPIC_API_KEY" in proc.stderr and not proc.stdout.strip(),
        "thiếu key của provider: nói rõ biến nào, stdout trống",
    )
    server, url = fixed_server(401, {"error": {"message": f"Incorrect API key provided: {CUSTOM}"}})
    proc = run_live("other", config, "--base-url", url)
    check(proc.returncode == 1 and "401" in proc.stderr, "máy chủ trả 401: lỗi")
    check(CUSTOM not in proc.stdout + proc.stderr and "***" in proc.stderr, "key trong thông báo lỗi bị che")
    server.shutdown()


def test_errors(check, stub_llm):
    key = {"TWINLEX_CUSTOM_API_KEY": CUSTOM}
    check("base URL" in live_error("other", **key), "thiếu base URL: lỗi rõ")
    check("ANTHROPIC_API_KEY" in live_error("anthropic"), "không có key nào: cũng báo thiếu key")
    message = live_error("other", stub_llm().url.removesuffix("/v1"), **key)
    check("404" in message, f"base URL thiếu /v1: báo mã 404 ({message[:120]})")

    server, url = fixed_server(200, {"hello": "world"})
    message = live_error("other", url, **key)
    check("OpenAI" in message, f"phản hồi không phải danh sách model: lỗi rõ ({message[:120]})")
    server.shutdown()

    message = live_error("other", "http://127.0.0.1:1", **key)
    check(bool(message.strip()) and CUSTOM not in message, "không kết nối được: lỗi, không lộ key")
