"""Test the `twinlex catalog` command without network: provider table and model suggestions, both from the gateway's bundled list.

uv run pytest -q packages/core/tests/test_catalog.py

- the provider table: what each provider needs (`auth`, `fields`), `other` has its own key variable (never OPENAI_API_KEY), accounts need
  no variable, OpenRouter's default is the translation default;
- the output matches the contract (`model-catalog.schema.json`) and is the only line of stdout;
- almost all suggested models have a price, all can translate, and each provider's default model is among them with a price;
- the command works with the network closed.

Two tests start the real command; the others call `catalog.build` directly.
"""

import json
import os
import subprocess
import sys

import pytest

from support.paths import CORE
from twinlex import catalog
from twinlex.config import CUSTOM_KEY_VAR, DEFAULT_MODEL
from twinlex.contracts.model_catalog import ModelCatalog

PRICED = ("openrouter", "openai", "anthropic", "gemini", "deepseek", "groq", "mistral")


def run_catalog(*args: str, offline: bool = True) -> subprocess.CompletedProcess:
    env = {k: v for k, v in os.environ.items() if not k.endswith("_API_KEY") and not k.startswith("TWINLEX_")}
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


def test_provider_table(check):
    out = one_line(run_catalog())
    ModelCatalog.model_validate(out)
    by_id = {p["id"]: p for p in out["providers"]}
    first = ["openrouter", "openai", "anthropic", "gemini", "deepseek", "groq", "mistral"]
    check(list(by_id)[:7] == first and list(by_id)[-1] == "other", "provider quen thuộc đứng đầu, 'Khác' đứng cuối")
    check(out["provider"] is None and out["models"] is None and out["source"] is None, "không --provider thì không có model")
    other = by_id["other"]
    check(
        [f["name"] for f in other["fields"]] == [CUSTOM_KEY_VAR] and [f["name"] for f in by_id["openai"]["fields"]] == ["OPENAI_API_KEY"],
        "'Khác' có biến key riêng, không phải OPENAI_API_KEY",
    )
    check(
        other["auth"] == "none" and other["needs_base_url"] is True and other["default_model"] is None,
        "'Khác' cần base URL, không cần key",
    )
    check(by_id["openrouter"]["default_model"] == DEFAULT_MODEL, "model mặc định của OpenRouter là model dịch mặc định")
    keyed = [p for p in out["providers"] if p["auth"] == "api_key"]
    check(all(any(f["secret"] for f in p["fields"]) and p["required_sets"] for p in keyed), "provider dùng key nào cũng nêu biến cần điền")
    for name in ("claude", "chatgpt"):
        account = by_id[name]
        check(
            (account["auth"], account["billing"], account["fields"]) == ("account", "plan", []),
            f"{name}: đăng nhập, trả bằng gói, không có biến key",
        )
    check(by_id["anthropic"]["auth"] == "api_key", "anthropic chỉ dùng API key")


def test_command_prints_the_registry_offline(check):
    out = one_line(run_catalog("--provider", "openai"))
    check(out == catalog.build("openai") and len(out["models"]) > 0, f"lệnh in đúng danh sách đi kèm ({len(out['models'])} model)")


@pytest.mark.parametrize("provider", PRICED)
def test_registry_models(provider, check):
    out = catalog.build(provider)
    ModelCatalog.model_validate(out)
    models = out["models"]
    default = {p["id"]: p["default_model"] for p in out["providers"]}[provider]
    prices = {m["id"]: m["price_in"] for m in models}
    ids = [m["id"] for m in models]
    check(
        out["source"] == "registry" and out["provider"] == provider and len(models) > 0,
        f"{provider}: có model gợi ý từ bảng giá ({len(models)})",
    )
    check(len(ids) == len(set(ids)), "không trùng")
    prefix = {p["id"]: p["prefix"] for p in out["providers"]}[provider]
    check(all(i.startswith(prefix + "/") for i in ids), "tên đã chuẩn hóa thành prefix/tên")
    unpriced = [m["id"] for m in models if m["price_in"] is None or m["price_out"] is None]
    check(
        len(unpriced) < len(models) / 10, f"gần như model nào cũng có giá, trừ model tự chọn model khác hoặc chưa công bố giá ({unpriced})"
    )
    check(prices.get(default) is not None, "model mặc định có giá")
    check(all(m["chat"] is True for m in models), "không có model tiếng nói, ảnh, embedding, guard")
    check(default in ids, f"model mặc định {default} có trong danh sách")


def test_self_chosen_endpoint_has_no_bundled_models(check):
    out = catalog.build("other")
    check(out["models"] == [] and out["source"] == "registry", "'Khác': cần danh sách trực tiếp")


def test_bad_arguments(check):
    proc = run_catalog("--provider", "khong-co")
    check(proc.returncode != 0 and "khong-co" in proc.stderr and not proc.stdout.strip(), "provider lạ: lỗi ở stderr, mã khác 0")
    proc = run_catalog("--live")
    check(proc.returncode != 0 and "--provider" in proc.stderr, "--live không kèm --provider: lỗi")
