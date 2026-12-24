"""Test the `twinlex catalog` command without network: provider table, model suggestions from LiteLLM's price table.

uv run pytest -q packages/core/tests/test_catalog.py

- the provider table: 8 rows, `other` has its own key variable (never OPENAI_API_KEY), OpenRouter's default is the translation default;
- the output matches the contract (`model-catalog.schema.json`) and is the only line of stdout;
- every suggested model has a price found by the registry's own key, none is a speech/image/embedding/guard model, and each provider's
  default model is among its suggestions (OpenRouter excepted: its models come from the live list);
- the command works with the network closed and with LiteLLM's remote table switched off by the command itself.

Two tests start the real command; the others call `catalog.build` directly, because a start costs over a second (LiteLLM).
"""

import json
import os
import subprocess
import sys
from unittest import mock

import pytest

from support.paths import CORE
from twinlex import catalog
from twinlex.catalog import NOT_CHAT_RE
from twinlex.config import CUSTOM_KEY_VAR, DEFAULT_MODEL
from twinlex.contracts.model_catalog import ModelCatalog

PRICED = ("openai", "anthropic", "gemini", "deepseek", "groq", "mistral")


def run_catalog(*args: str, offline: bool = True) -> subprocess.CompletedProcess:
    env = {k: v for k, v in os.environ.items() if not k.endswith("_API_KEY") and not k.startswith(("TWINLEX_", "LITELLM_"))}
    if offline:  # nothing may be fetched: a dead proxy makes any connection attempt fail at once
        env.update(
            HTTP_PROXY="http://127.0.0.1:1",
            HTTPS_PROXY="http://127.0.0.1:1",
            http_proxy="http://127.0.0.1:1",
            https_proxy="http://127.0.0.1:1",
        )
    return subprocess.run(
        [sys.executable, "-m", "twinlex.cli", "catalog", *args], capture_output=True, text=True, env=env, cwd=CORE, timeout=180
    )


def one_line(proc: subprocess.CompletedProcess) -> dict:
    lines = [line for line in proc.stdout.splitlines() if line.strip()]
    assert proc.returncode == 0, proc.stderr
    assert len(lines) == 1, proc.stdout
    return json.loads(lines[0])


def build(provider: str) -> dict:
    with mock.patch.dict(os.environ):  # the catalog sets a LiteLLM variable
        return catalog.build(provider)


def test_provider_table(check):
    out = one_line(run_catalog())
    ModelCatalog.model_validate(out)
    by_id = {p["id"]: p for p in out["providers"]}
    check(
        list(by_id) == ["openrouter", "openai", "anthropic", "gemini", "deepseek", "groq", "mistral", "other"],
        "8 provider theo thứ tự hiển thị",
    )
    check(out["provider"] is None and out["models"] is None and out["source"] is None, "không --provider thì không có model")
    other = by_id["other"]
    check(
        other["key_var"] == CUSTOM_KEY_VAR and other["key_var"] != by_id["openai"]["key_var"],
        "'Khác' có biến key riêng, không phải OPENAI_API_KEY",
    )
    check(
        other["requires_key"] is False and other["needs_base_url"] is True and other["default_model"] is None,
        "'Khác' cần base URL, không cần key",
    )
    check(by_id["openrouter"]["default_model"] == DEFAULT_MODEL, "model mặc định của OpenRouter là model dịch mặc định")
    check(all(p["requires_key"] for p in out["providers"] if p["id"] != "other"), "mọi provider ngoài 'Khác' cần key")
    check(
        by_id["openrouter"]["live_only"] and other["live_only"] and not by_id["anthropic"]["live_only"],
        "OpenRouter và 'Khác' chỉ đủ bằng danh sách trực tiếp",
    )


def test_command_prints_the_registry_offline(check):
    out = one_line(run_catalog("--provider", "openai"))
    check(out == build("openai") and len(out["models"]) > 0, f"lệnh in đúng danh sách của bảng giá đi kèm ({len(out['models'])} model)")


@pytest.mark.parametrize("provider", PRICED)
def test_registry_models(provider, check):
    out = build(provider)
    ModelCatalog.model_validate(out)
    models = out["models"]
    ids = [m["id"] for m in models]
    check(
        out["source"] == "registry" and out["provider"] == provider and len(models) > 0,
        f"{provider}: có model gợi ý từ bảng giá ({len(models)})",
    )
    check(len(ids) == len(set(ids)), "không trùng")
    prefix = {p["id"]: p["prefix"] for p in out["providers"]}[provider]
    check(all(i.startswith(prefix + "/") for i in ids), "tên đã chuẩn hóa thành prefix/tên")
    check(
        all(m["price_in"] is not None and m["price_out"] is not None for m in models), "mọi model tra được giá bằng khóa gốc của registry"
    )
    check(
        not [i for i in ids if NOT_CHAT_RE.search(i)] and all(m["chat"] is True for m in models),
        "không có model tiếng nói, ảnh, embedding, guard",
    )
    default = {p["id"]: p["default_model"] for p in out["providers"]}[provider]
    check(default in ids, f"model mặc định {default} có trong danh sách")


@pytest.mark.parametrize("provider", ["openrouter", "other"])
def test_live_only_providers_have_no_registry_models(provider, check):
    out = build(provider)
    check(out["models"] == [] and out["source"] == "registry", f"{provider}: bảng giá không đủ, cần danh sách trực tiếp")


def test_bad_arguments(check):
    proc = run_catalog("--provider", "khong-co")
    check(proc.returncode != 0 and "khong-co" in proc.stderr and not proc.stdout.strip(), "provider lạ: lỗi ở stderr, mã khác 0")
    proc = run_catalog("--live")
    check(proc.returncode != 0 and "--provider" in proc.stderr, "--live không kèm --provider: lỗi")
