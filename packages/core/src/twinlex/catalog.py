"""The `catalog` command: providers, accounts and models the app offers in its settings screen.

The lists come from the model gateway (`twinlex-gateway catalog`) and are passed on unchanged. Without a provider it is the provider table.
With `--provider` it adds that provider's models, either from the gateway's bundled list (offline, fixed by its version) or, with `--live`,
from the provider itself. The bundled list is not complete; the app lets the user type any model, these lists are only suggestions.
"""

import os

from . import gateway
from .config import CUSTOM_KEY_VAR, missing_key


class CatalogError(RuntimeError):
    pass


def _live_environment(provider_id: str) -> dict[str, str]:
    """The gateway's environment for a live list. The self-chosen endpoint (`other`) gets only `TWINLEX_CUSTOM_API_KEY`, never another
    provider's key, and no key at all when that is empty."""
    env = gateway.environment()
    if provider_id == "other":
        env[gateway.NAMED_VARS] = ""
        env[CUSTOM_KEY_VAR] = os.environ.get(CUSTOM_KEY_VAR, "")
    return env


def build(provider_id: str | None, live: bool = False, base_url: str | None = None) -> dict:
    """The JSON the command prints (schema `model-catalog.schema.json`). For a live list the keys are read from the environment (the caller
    loaded the env file)."""
    args = ["catalog"]
    if provider_id is not None:
        args.append(f"--provider={provider_id}")
    if live:
        args.append("--live")
    if base_url:
        args.append(f"--base-url={base_url}")
    try:
        if not live or provider_id is None:
            return gateway.run_command(*args)
        provider = next((p for p in gateway.providers() if p["id"] == provider_id), None)
        if provider and (missing := missing_key(provider)):
            raise CatalogError(f"thiếu key {missing} để lấy danh sách model của {provider['label']}")
        return gateway.run_command(*args, env=_live_environment(provider_id))
    except gateway.GatewayError as e:
        raise CatalogError(str(e)) from e
