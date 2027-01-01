"""Test that neither the token of a signed-in account nor a provider key shows up anywhere outside its own file.

  uv run pytest -q packages/core/tests/test_secrets_stay_inside.py

A real `translate --progress-json` with a model of an account: the compiled gateway calls the account's own host, which is played by the
fake LLM server behind support/https_front.py. The first calls succeed, then the server refuses with a 401 that repeats the token, as
providers do. The tokens have no shape a pattern could recognise. They, and the keys in the configuration file, must not appear in the
command line of any process of the run, on stdout (the events the app forwards to its interface) or stderr, or in any file of the output
directory (run.log, result.json, runs.jsonl, .resume.json...). No call may fall back to a key.
"""

import json
import os
import subprocess
import sys
import time

import psutil
import pytest

from support.https_front import HttpsFront
from support.paths import CORE, FIXTURES

ACCESS = "canary0access0token0of0the0account"
REFRESH = "canary0refresh0token0of0the0account"
API_KEY = "canary0key0of0the0same0provider"
AWS_ID = "canary0id0of0another0provider"
HOST = "api.kimi.com"


def command_lines(root: psutil.Process) -> set[str]:
    """Command line of `root` and of every process under it."""
    seen = set()
    try:
        processes = [root, *root.children(recursive=True)]
    except psutil.Error:  # it has ended
        return seen
    for process in processes:
        try:
            seen.add(" ".join(process.cmdline()))
        except psutil.Error:
            pass
    return seen


@pytest.mark.slow
def test_account_token_and_keys_appear_nowhere(check, stub_llm, tmp_path):
    accounts, settings, out = tmp_path / "accounts.json", tmp_path / "settings.txt", tmp_path / "out"
    credential = {"type": "oauth", "access": ACCESS, "refresh": REFRESH, "expires": int((time.time() + 86400) * 1000)}
    saved = {"version": 1, "device_id": "may-thu", "accounts": {"kimi-coding": {"credential": credential}}}
    accounts.write_text(json.dumps(saved), encoding="utf-8")
    settings.write_text(f"KIMI_API_KEY={API_KEY}\nAWS_ACCESS_KEY_ID={AWS_ID}\n", encoding="utf-8")
    stub = stub_llm(log=True, fail401_after=4)
    cmd = [sys.executable, "-m", "twinlex.cli", "translate", str(FIXTURES / "text.pdf"), "--pages", "1-2", "--out", str(out)]
    cmd += ["--progress-json", "--ignore-cache", "--model", "kimi-code/k3", "--env-file", str(settings)]
    stdout_file, stderr_file = tmp_path / "stdout.txt", tmp_path / "stderr.txt"
    commands: set[str] = set()
    with HttpsFront(stub.port, [HOST], tmp_path) as front, stdout_file.open("wb") as stdout, stderr_file.open("wb") as stderr:
        variables = {**os.environ, **front.variables, "TWINLEX_ACCOUNTS_FILE": str(accounts)}
        proc = subprocess.Popen(cmd, stdout=stdout, stderr=stderr, env=variables, cwd=CORE)
        root = psutil.Process(proc.pid)
        deadline = time.monotonic() + 600
        while proc.poll() is None and time.monotonic() < deadline:
            commands |= command_lines(root)
            time.sleep(0.1)
        if proc.poll() is None:
            proc.kill()
        proc.wait()
    outputs = {"stdout": stdout_file.read_bytes(), "stderr": stderr_file.read_bytes()}
    events = [json.loads(line) for line in outputs["stdout"].decode("utf-8").splitlines() if line.strip()]

    print("== lần chạy đã dùng tài khoản thật sự")
    check.require(events and events[-1]["type"] == "error", f"lần chạy dừng bằng sự kiện error ({outputs['stderr'][-500:]!r})")
    refusal = events[-1]
    check(refusal.get("code") == "auth" and "***" in refusal["message"], f"lỗi auth, chỗ máy chủ lặp lại token đã được che ({refusal})")
    used = set(stub.auths())
    check(len(stub.requests()) > 4 and used == {f"Bearer {ACCESS}"}, f"mọi lượt gọi dùng token tài khoản ({used})")
    check(HOST in front.hosts, f"gọi tới máy chủ của tài khoản ({set(front.hosts)})")
    check(any("twinlex-gateway" in c for c in commands), "có thấy tiến trình của cổng")
    files = {str(p.relative_to(out)): p.read_bytes() for p in out.rglob("*") if p.is_file()}
    check({"run.log", "result.json", "runs.jsonl"} <= files.keys(), f"đủ các file để quét ({sorted(files)})")

    print("== quét")
    places = {**outputs, **files, "dòng lệnh": "\n".join(sorted(commands)).encode()}
    for name, secret in (("access token", ACCESS), ("refresh token", REFRESH), ("API key", API_KEY), ("AWS key id", AWS_ID)):
        found = [place for place, content in places.items() if secret.encode() in content]
        check(not found, f"{name} không có ở đâu ({found or f'{len(places)} nơi'})")
