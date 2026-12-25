"""Test key redaction (`config.redact`) and that configuration comes only from --env-file.

  uv run pytest -q packages/core/tests/test_redact.py

Unit part: `*_API_KEY` values in the environment, every variable the provider catalog marks as secret,
key-like strings and Bearer, placeholder and too-short values not treated as keys, the
wrapped stderr stream, JSONL events and the Progress log. Real-run part: `translate --progress-json` against a fake server that always
returns 401 with the key; the key must not leak into stdout (events), stderr, run.log or result.json; and a config file in the working
directory cannot change where the key or model is sent. The real-run part translates 2 pages of tools/golden/fixtures/text.pdf (no
samples/ needed).
"""

import io
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from support.paths import CORE, FIXTURES
from twinlex import config, gateway
from twinlex.events import Progress

SECRET = "sk-or-v1-redactcheck9876543210zyxwvu"
PDF = FIXTURES / "text.pdf"


def test_redact_unit(check, monkeypatch, capsys):
    print("== che key trong chuỗi")
    monkeypatch.setenv("ZZ_TEST_API_KEY", "abcdef123456789")
    monkeypatch.setenv("ZZ_OTHER_SECRET", "shhh-secret-value")
    monkeypatch.setenv("ZZ_PLACEHOLDER_API_KEY", "sk-or-DIEN-KEY-CUA-BAN")
    monkeypatch.setenv("ZZ_SHORT_API_KEY", "abc")
    monkeypatch.setenv("ZZ_NOT_A_KEY", "plainvalue123")
    check(config.redact("401: key abcdef123456789 sai") == "401: key *** sai", "giá trị biến *_API_KEY bị che")
    check(config.redact("lỗi shhh-secret-value") == "lỗi ***", "biến *_SECRET cũng bị che")
    check(
        config.redact("Incorrect API key: sk-proj-AbCdEfGh1234 end") == "Incorrect API key: *** end",
        "chuỗi giống key (sk-...) bị che dù không có trong môi trường",
    )
    check(config.redact("Authorization: Bearer eyJhbGciOi.abc-def_123") == "Authorization: ***", "Bearer token bị che")
    check("sk-or-DIEN-KEY-CUA-BAN" not in config.secret_values(), "giá trị giữ chỗ của file mẫu không được tính là key bí mật")
    check(config.redact("abc và plainvalue123") == "abc và plainvalue123", "giá trị quá ngắn hoặc biến không phải key không bị che")
    check(config.redact("") == "" and config.redact("không có gì") == "không có gì", "chuỗi rỗng và chuỗi sạch giữ nguyên")
    jwt = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJ1c2VyLTEyMyJ9.c2lnbmF0dXJlLXRlc3Q"
    check(config.redact(f"token {jwt}, hết") == "token ***, hết", "token dạng JWT bị che dù không có trong môi trường")
    check(config.redact("eyJ là đầu của mọi JWT") == "eyJ là đầu của mọi JWT", "chữ thường nhắc tới eyJ thì giữ nguyên")
    monkeypatch.setattr(config, "_registered", set())
    config.register_secret("0123abcd-token-cua-cong")
    check(config.redact("gửi 0123abcd-token-cua-cong đi", patterns=False) == "gửi *** đi", "token của cổng bị che ở mọi chế độ")
    monkeypatch.setenv("ZZ_LONG_API_KEY", "abcdef123456789-extra-long")
    check(
        config.redact("a abcdef123456789-extra-long b abcdef123456789 c") == "a *** b *** c",
        "key dài chứa key ngắn: thay giá trị dài trước, không để lại đuôi",
    )
    print("== luồng bọc và Progress")
    buf = io.StringIO()
    stream = config.RedactingStream(buf)
    stream.write("lỗi abcdef123456789\n")
    stream.flush()
    check(buf.getvalue() == "lỗi ***\n", "RedactingStream che chữ ghi qua nó và chuyển tiếp flush")
    out = io.StringIO()
    p = Progress(jsonl=True, out=out)
    p.error("401 abcdef123456789 sai", log_path="/x/abcdef123456789")
    p.stage("translate", "key abcdef123456789")
    lines = [json.loads(line) for line in out.getvalue().splitlines()]
    check(
        all("abcdef123456789" not in json.dumps(e) for e in lines) and len(lines) == 2, "sự kiện JSONL không chứa key và vẫn là JSON hợp lệ"
    )
    capsys.readouterr()
    Progress().log("log abcdef123456789")
    cap = capsys.readouterr().out
    check("abcdef123456789" not in cap and "***" in cap, "Progress.log che key")


def test_every_secret_of_the_catalog_is_redacted(check, monkeypatch):
    fields = {f["name"]: f["secret"] for p in gateway.providers() for f in p["fields"]}
    secrets = sorted(name for name, secret in fields.items() if secret)
    known = {"AWS_BEARER_TOKEN_BEDROCK", "AWS_ACCESS_KEY_ID", "HF_TOKEN", config.CUSTOM_KEY_VAR}
    check(known <= set(secrets), f"danh mục có {len(secrets)} biến bí mật")
    for i, name in enumerate(secrets):
        value = f"gia-tri-bi-mat-{i:03}"
        monkeypatch.setenv(name, value)
        check(config.redact(f"lỗi 403: {value} sai", patterns=False) == "lỗi 403: *** sai", f"{name} bị che")
        check(name not in gateway._system_environment(), f"{name} không theo môi trường chung sang cổng")
    # Hiding a region or a project name would only garble the messages
    hidden = sorted(name for name, secret in fields.items() if not secret and config.SECRET_NAME_RE.search(name))
    check(hidden == [], f"biến không bí mật thì không che ({hidden})")


# The file the app writes (apps/desktop/src-tauri/src/model_config.rs locks the same literal): sorted names, one `NAME=value` per
# line, a key may contain `=`, the custom key is present even when empty
MANAGED_ENV_FILE = (
    "ANTHROPIC_API_KEY=sk-ant-test=abc==def\n"
    "OPENAI_API_KEY=sk-openai-0123456789\n"
    "TWINLEX_API_BASE=http://localhost:11434/v1\n"
    "TWINLEX_CUSTOM_API_KEY=\n"
)


def test_managed_env_file_format(check, monkeypatch, tmp_path):
    for name in ("ANTHROPIC_API_KEY", "OPENAI_API_KEY", "TWINLEX_API_BASE", "TWINLEX_CUSTOM_API_KEY"):
        monkeypatch.setenv(name, "")  # makes monkeypatch remove at the end what load_env_file is going to set
        monkeypatch.delenv(name)
    path = tmp_path / "model-config.txt"
    path.write_text(MANAGED_ENV_FILE, encoding="utf-8")
    config.load_env_file(path)
    check(os.environ["ANTHROPIC_API_KEY"] == "sk-ant-test=abc==def", "key chứa dấu = được đọc nguyên vẹn")
    check("TWINLEX_CUSTOM_API_KEY" in os.environ and os.environ["TWINLEX_CUSTOM_API_KEY"] == "", "biến key riêng có mặt dù rỗng")
    check(os.environ["TWINLEX_API_BASE"] == "http://localhost:11434/v1", "base URL đọc đúng")
    check(
        config.redact("401 sk-ant-test=abc==def và sk-openai-0123456789") == "401 *** và ***",
        "mọi key của file đều bị che, kể cả key chứa =",
    )
    check(
        config.custom_endpoint_key("openai/llama3.2") == config.NO_KEY_PLACEHOLDER,
        "key riêng rỗng: dùng giá trị giữ chỗ, không phải key OpenAI",
    )


def run_translate(tmp: Path, cwd: Path, extra_env: dict, *args: str) -> subprocess.CompletedProcess:
    env = {k: v for k, v in os.environ.items() if not (k.endswith("_API_KEY") or k.startswith("TWINLEX_"))}
    env.update(extra_env)
    return subprocess.run(
        [
            sys.executable,
            "-m",
            "twinlex.cli",
            "translate",
            str(PDF),
            "--pages",
            "1-2",
            "--out",
            str(tmp / "out"),
            "--progress-json",
            *args,
        ],
        capture_output=True,
        text=True,
        env=env,
        cwd=cwd,
    )


@pytest.mark.slow
def test_key_never_leaks_from_real_runs(check, stub_llm, tmp_path):
    print("== key sai không lọt ra log hay sự kiện")
    stub = stub_llm(fail401_after=3)  # the error comes in the translate step, after run.log is opened
    tmp = tmp_path
    # without the cache: answers left by another test would let the run end before the refused request
    args = ("--ignore-cache", "--model", "openai/stub", "--api-base", stub.url, "--env-file", os.devnull)
    proc = run_translate(tmp, CORE, {"OPENAI_API_KEY": SECRET}, *args)
    check(proc.returncode != 0, f"dịch thất bại vì key sai (mã {proc.returncode})")
    events = [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]
    check(any(e["type"] == "error" for e in events), "có sự kiện error")
    run_log = (tmp / "out" / "run.log").read_text(encoding="utf-8") if (tmp / "out" / "run.log").exists() else ""
    result = (tmp / "out" / "result.json").read_text(encoding="utf-8") if (tmp / "out" / "result.json").exists() else ""
    for name, blob in (("stdout", proc.stdout), ("stderr", proc.stderr), ("run.log", run_log), ("result.json", result)):
        check(SECRET not in blob and "redactcheck" not in blob, f"{name} không chứa key")
    check(bool(run_log) and bool(result), "run.log và result.json có được ghi")
    # a config file in the working directory and next to the PDF cannot change where the key or model is sent
    work = tmp / "work"
    work.mkdir()
    dotenv = work / ("." + "env")
    dotenv.write_text(
        "OPENAI_API_KEY=sk-from-working-dir-0000000\nTWINLEX_API_BASE=http://127.0.0.1:9/v1\nTWINLEX_MODEL=openai/doi-model\n",
        encoding="utf-8",
    )
    envfile = tmp / "chon.settings"
    envfile.write_text(f"OPENAI_API_KEY={SECRET}\nTWINLEX_API_BASE={stub.url}\nTWINLEX_MODEL=openai/stub\n", encoding="utf-8")
    proc = run_translate(tmp, work, {}, "--env-file", str(envfile))
    result = json.loads((tmp / "out" / "result.json").read_text(encoding="utf-8"))
    check(result.get("model") == "openai/stub", f"model lấy từ --env-file, không phải file ở thư mục làm việc ({result.get('model')})")
    check(
        "127.0.0.1:9/" not in proc.stderr + proc.stdout and "sk-from-working-dir" not in proc.stderr + proc.stdout,
        "nơi gửi key không bị file ở thư mục làm việc đổi",
    )
    check(SECRET not in proc.stdout + proc.stderr, "key trong --env-file cũng không lộ khi lỗi")
