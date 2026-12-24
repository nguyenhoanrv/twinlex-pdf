"""Test the `twinlex check` command against three fake LLM servers (reports price, no price, always 401 with the key), no API spend.

uv run pytest -q packages/core/tests/test_check_command.py

- valid config: stdout is exactly one JSON line {ok, model, latency_s, price_known, error}, exit code 0; --model overrides the file's model;
- provider that reports no price (and LiteLLM has no price table for it): price_known false;
- authentication error containing the key: ok false, error has the key redacted, the key appears in neither stdout nor stderr, exit code 1;
- missing config file, missing key, cannot connect: ok false with a reason.

The first and the third case start the real command; the others call `check_connection`, whose report the command prints as is.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path
from unittest import mock

from support.paths import CORE
from twinlex.cli import check_connection

KEY = "sk-checkcmd-SECRET-0123456789abcdef"
KEYS = {"ok", "model", "latency_s", "price_known", "error"}


def env_file(tmp: Path, name: str, lines: list[str]) -> Path:
    path = tmp / name
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def run_check(env: Path, *extra: str) -> tuple[int, list[str], str]:
    clean = {k: v for k, v in os.environ.items() if not k.endswith("_API_KEY") and not k.startswith(("TWINLEX_", "LITELLM_"))}
    proc = subprocess.run(
        [sys.executable, "-m", "twinlex.cli", "check", "--env-file", str(env), *extra],
        capture_output=True,
        text=True,
        env=clean,
        cwd=CORE,
        timeout=120,
    )
    return proc.returncode, [line for line in proc.stdout.splitlines() if line.strip()], proc.stderr


def report_of(env: Path) -> dict:
    with mock.patch.dict(os.environ):  # check_connection loads the file into the environment
        return check_connection(env, None)


def test_check_command(check, stub_llm, tmp_path):
    priced, no_cost, failing = stub_llm(), stub_llm(no_cost=True), stub_llm(fail401=True)
    tmp = tmp_path
    base = [f"OPENAI_API_KEY={KEY}", "TWINLEX_MODEL=openai/stub"]

    print("== cấu hình đúng")
    good = env_file(tmp, "good.env", [*base, f"TWINLEX_API_BASE={priced.url}"])
    code, out, err = run_check(good)
    report = json.loads(out[0]) if len(out) == 1 else {}
    check(len(out) == 1 and set(report) == KEYS, f"stdout đúng một dòng JSON có đủ trường ({out[:2]})")
    check(
        code == 0 and report.get("ok") is True and report.get("model") == "openai/stub" and report.get("error") is None,
        f"ok true, model của file, error null, mã 0 ({report}, mã {code})",
    )
    check(
        isinstance(report.get("latency_s"), (int, float)) and report["latency_s"] >= 0 and report.get("price_known") is True,
        "có latency_s, nhà cung cấp báo giá nên price_known true",
    )
    check(KEY not in "".join(out) + err, "không in key")

    print("== không biết giá")
    nocost = env_file(tmp, "nocost.env", [*base, f"TWINLEX_API_BASE={no_cost.url}"])
    report = report_of(nocost)
    check(report["ok"] is True and report["price_known"] is False, f"price_known false khi không có giá ({report})")

    print("== lỗi")
    bad = env_file(tmp, "bad.env", [*base, f"TWINLEX_API_BASE={failing.url}"])
    code, out, err = run_check(bad, "--model", "openai/stub-khac")
    report = json.loads(out[0]) if len(out) == 1 else {}
    check(
        code == 1 and report.get("ok") is False and bool(report.get("error")) and report.get("latency_s") is None,
        f"lỗi xác thực: ok false, có error, mã 1 ({str(report)[:160]})",
    )
    check(report.get("model") == "openai/stub-khac", "--model thay model của file")
    check(KEY not in "".join(out) + err and "***" in report.get("error", ""), "key trong thông báo lỗi của nhà cung cấp đã bị che")
    report = report_of(tmp / "khong-co.env")
    check(report["ok"] is False and "khong-co.env" in report["error"], f"thiếu file cấu hình: báo rõ ({report['error']})")
    nokey = env_file(tmp, "nokey.env", ["TWINLEX_MODEL=openrouter/deepseek/deepseek-chat", "OPENROUTER_API_KEY=DIEN-KEY"])
    report = report_of(nokey)
    check(
        report["ok"] is False and "thiếu key" in report["error"] and report["model"] == "openrouter/deepseek/deepseek-chat",
        f"thiếu key: báo rõ ({report})",
    )
    closed = env_file(tmp, "closed.env", [*base, "TWINLEX_API_BASE=http://127.0.0.1:1/v1"])
    started = time.monotonic()
    report = report_of(closed)
    check(
        report["ok"] is False and bool(report["error"]),
        f"không kết nối được: ok false sau {time.monotonic() - started:.0f} s",
    )
