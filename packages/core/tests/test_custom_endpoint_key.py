"""Test which key reaches a self-chosen OpenAI-compatible endpoint ("Khác" in the app), against the fake server.

uv run pytest -q packages/core/tests/test_custom_endpoint_key.py

- with `TWINLEX_API_BASE` and `TWINLEX_CUSTOM_API_KEY` present (even empty) the core sends exactly that key, or a
  placeholder when it is empty, and never the `OPENAI_API_KEY` of the same file: for the connection check, the assistant, and a real
  translation (whose model calls go through the review proxy);
- an old `.env` without the new variable behaves as before: the endpoint receives `OPENAI_API_KEY`.
"""

import os
import subprocess
import sys
from pathlib import Path
from unittest import mock

import pytest

from support.paths import CORE, FIXTURES
from twinlex.cli import check_connection

CANARY = "sk-openai-CANARY-0123456789abcdef"
CUSTOM = "custom-key-ENDPOINT-0123456789"
PDF = FIXTURES / "text.pdf"


def config_file(tmp: Path, name: str, *lines: str) -> Path:
    path = tmp / name
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def clean_env() -> dict:
    return {k: v for k, v in os.environ.items() if not k.endswith("_API_KEY") and not k.startswith("TWINLEX_")}


def report_of(config: Path) -> dict:
    with mock.patch.dict(os.environ):  # check_connection loads the file into the environment
        return check_connection(config, None)


def endpoint_lines(stub_url: str, *extra: str) -> list[str]:
    return [f"OPENAI_API_KEY={CANARY}", "TWINLEX_MODEL=openai/stub", f"TWINLEX_API_BASE={stub_url}", *extra]


def test_check_sends_only_the_custom_key(check, stub_llm, tmp_path):
    stub = stub_llm(log=True)
    report = report_of(config_file(tmp_path, "empty-key.txt", *endpoint_lines(stub.url, "TWINLEX_CUSTOM_API_KEY=")))
    check(report["ok"] is True, f"không key: kiểm kết nối đạt ({report})")
    check(stub.auths() == ["Bearer no-key"], f"không key: gửi giá trị giữ chỗ, không phải key OpenAI ({stub.auths()})")

    stub = stub_llm(log=True)
    report = report_of(config_file(tmp_path, "real-key.txt", *endpoint_lines(stub.url, f"TWINLEX_CUSTOM_API_KEY={CUSTOM}")))
    check(report["ok"] is True and stub.auths() == [f"Bearer {CUSTOM}"], f"có key riêng: gửi đúng key đó ({stub.auths()})")
    check(CANARY not in "".join(stub.auths()), "key OpenAI không bao giờ tới endpoint tự chọn")

    stub = stub_llm(log=True)
    report = report_of(config_file(tmp_path, "old-style.txt", *endpoint_lines(stub.url)))
    check(
        report["ok"] is True and stub.auths() == [f"Bearer {CANARY}"],
        f"file .env cũ không có biến mới: hành vi cũ, dùng OPENAI_API_KEY ({stub.auths()})",
    )


def test_failing_endpoint_does_not_leak_either_key(check, stub_llm, tmp_path):
    stub = stub_llm(fail401=True)
    config = config_file(tmp_path, "failing.txt", *endpoint_lines(stub.url, f"TWINLEX_CUSTOM_API_KEY={CUSTOM}"))
    proc = subprocess.run(
        [sys.executable, "-m", "twinlex.cli", "check", "--env-file", str(config)],
        capture_output=True,
        text=True,
        env=clean_env(),
        cwd=CORE,
        timeout=120,
    )
    check(
        proc.returncode == 1 and CUSTOM not in proc.stdout + proc.stderr and CANARY not in proc.stdout + proc.stderr,
        "lỗi 401 chứa key: không lộ ra stdout hay stderr",
    )


def test_old_file_sends_only_the_key_of_the_model_prefix(check, stub_llm, tmp_path):
    stub = stub_llm(log=True)
    other = "sk-ant-CANARY-0123456789abcdef"
    lines = [f"OPENAI_API_KEY={CANARY}", f"ANTHROPIC_API_KEY={other}", f"TWINLEX_API_BASE={stub.url}"]
    report_of(config_file(tmp_path, "openai.txt", *lines, "TWINLEX_MODEL=openai/stub"))
    report_of(config_file(tmp_path, "anthropic.txt", *lines, "TWINLEX_MODEL=anthropic/stub"))
    report_of(config_file(tmp_path, "unknown.txt", *lines, "TWINLEX_MODEL=may-chu-la/stub"))
    check(
        stub.auths() == [f"Bearer {CANARY}", f"Bearer {other}", "Bearer no-key"],
        f"mỗi lượt chỉ mang key của tiền tố trong tên model, tiền tố lạ thì không mang key nào ({stub.auths()})",
    )


def test_account_model_does_not_go_to_a_self_chosen_endpoint(check, stub_llm, tmp_path):
    stub = stub_llm(log=True)
    config = config_file(tmp_path, "account.txt", f"TWINLEX_API_BASE={stub.url}", "TWINLEX_MODEL=claude/claude-sonnet-4-5")
    report = report_of(config)
    check(report["ok"] is False and "Claude" in report["error"] and stub.auths() == [], f"báo lỗi rõ, không gọi đi đâu ({report})")


@pytest.mark.slow
def test_translation_sends_only_the_custom_key(check, stub_llm, tmp_path):
    stub = stub_llm(log=True)
    config = config_file(tmp_path, "translate.txt", *endpoint_lines(stub.url, "TWINLEX_CUSTOM_API_KEY="))
    out = tmp_path / "out"
    proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "twinlex.cli",
            "translate",
            str(PDF),
            "--pages",
            "1",
            "--out",
            str(out),
            "--progress-json",
            "--env-file",
            str(config),
        ],
        capture_output=True,
        text=True,
        env=clean_env(),
        cwd=CORE,
        timeout=900,
    )
    check(proc.returncode == 0, f"dịch 1 trang tới endpoint tự chọn thành công (mã {proc.returncode}, {proc.stderr[-300:]})")
    auths = stub.auths()
    check(len(auths) > 0 and set(auths) == {"Bearer no-key"}, f"mọi request mang giá trị giữ chỗ ({sorted(set(auths))})")
    check(CANARY not in proc.stdout + proc.stderr, "key OpenAI không có trong đầu ra")
