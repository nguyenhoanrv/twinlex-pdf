"""Configuration: environment variables and the .env file.

Models are written `<prefix>/<name>`, for example `openrouter/deepseek/deepseek-chat`, `anthropic/claude-sonnet-4-5`,
`gemini/gemini-2.5-pro`, `openai/gpt-4o`, or `openai/<name>` plus TWINLEX_API_BASE for a self-chosen
OpenAI-compatible server (Ollama, LM Studio...). The prefix alone decides who pays: a provider's prefix uses the API key in that
provider's environment variable (OPENROUTER_API_KEY, ANTHROPIC_API_KEY, GEMINI_API_KEY, OPENAI_API_KEY, DEEPSEEK_API_KEY...), an
account's prefix (`claude/`, `chatgpt/`...) uses the sign-in that the gateway keeps. `twinlex catalog` lists them all.

twinlex's own variables:
  TWINLEX_MODEL         translation model (default openrouter/deepseek/deepseek-chat)
  TWINLEX_REVIEW_MODEL  model for the review pass (default = translation model)
  TWINLEX_GLOSSARY_MODEL model for pass 0 glossary extraction, a cheap model can be chosen (default = translation model)
  TWINLEX_API_BASE      base URL for a self-chosen OpenAI-compatible server
  TWINLEX_QPS           requests per second to the provider, also the number of translation requests run in parallel (default 8)
  TWINLEX_MERGE_BATCHES how many of BabelDOC's batches may share one LLM call (default 3; 1 sends each batch on its own)
  TWINLEX_WORKERS       parallel threads for pass 0 glossary extraction and for the contents pages (default 16)
  TWINLEX_PROVIDER_SORT for OpenRouter models: pick providers by throughput (default), latency or price;
                              default lets OpenRouter split as before (see llm.check_provider_sort)
  TWINLEX_GATEWAY       path of the model gateway's executable (see gateway.executable for where it is looked for otherwise)
"""

import json
import os
import re
import sys
from dataclasses import dataclass
from pathlib import Path

DEFAULT_MODEL = "openrouter/deepseek/deepseek-chat"
ENV_LINE = re.compile(r"^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$")
PLACEHOLDER = "DIEN-KEY"  # placeholder value in the sample file
# Variable of the key of a self-chosen OpenAI-compatible endpoint ("Khác" in the app). It is never `OPENAI_API_KEY`: a real OpenAI key
# must not be sent to an arbitrary URL. When this variable is present in the environment (even empty) together with an api_base, the
# core sends exactly this value (see `custom_endpoint_key`) and no other provider's key.
CUSTOM_KEY_VAR = "TWINLEX_CUSTOM_API_KEY"
NO_KEY_PLACEHOLDER = "no-key"  # sent as the bearer token to a self-chosen endpoint that needs none (Ollama, LM Studio)
# Models that their provider has switched off, and the successor it names, called with the same key. DeepSeek discontinued `deepseek-chat`
# on 2026-07-24 (at the end it was V4 Flash without thinking) and sends V4 Flash on to the model behind `deepseek-flash`:
# https://api-docs.deepseek.com/updates. OpenRouter's own `openrouter/deepseek/deepseek-chat` is another service and stays as it is.
SUCCESSORS = {"deepseek/deepseek-chat": "deepseek/deepseek-flash"}
# Variable names of the old spike scripts: accepted as a fallback key source for OpenRouter
LEGACY_KEY_VARS = ("PDF2ZH_OPENAI_COMPATIBLE_API_KEY", "PDF2ZH_TERM_OPENAI_COMPATIBLE_API_KEY")


# Names of variables that hold a secret. Every field the provider catalog marks as secret has to match (test_redact.py).
SECRET_NAME_RE = re.compile(r"(?:API_KEY|API_TOKEN|ACCESS_KEY(?:_ID)?|SECRET|TOKEN(?:_BEDROCK)?)$", re.I)
# Keys (`sk-...`), a Bearer header, and JWTs (the tokens of a sign-in)
KEY_PATTERN_RE = re.compile(
    r"\b(?:sk-[A-Za-z0-9_\-]{8,}|Bearer\s+[A-Za-z0-9._\-]{12,}|eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}(?:\.[A-Za-z0-9_\-]*)?)"
)
MIN_SECRET_LEN = 6
_registered: set[str] = set()  # secrets that are in no environment variable (the gateway's token)


def register_secret(value: str) -> None:
    """Makes `redact` hide `value` from now on."""
    _registered.add(value)


def secret_values() -> list[str]:
    """Registered secrets and the values of environment variables named like `*_API_KEY`, longest first (a long value is replaced before a
    value inside it)."""
    found = {
        v.strip() for k, v in os.environ.items() if SECRET_NAME_RE.search(k) and len(v.strip()) >= MIN_SECRET_LEN and PLACEHOLDER not in v
    }
    return sorted(found | _registered, key=len, reverse=True)


def redact(text: str, patterns: bool = True) -> str:
    """Redacts every `*_API_KEY` value and (when `patterns`) key-like strings (`sk-...`, `Bearer ...`, JWTs) in `text`: a provider's 401 or
    402 error can contain part of the key.

    The JSON-escaped form of the key is redacted too, because `text` can be a JSON line. `patterns=False` is for legitimate text such as
    the assistant's answers (an explanation of code containing `sk-...` must not turn into `***`)."""
    for value in secret_values():
        text = text.replace(value, "***")
        escaped = json.dumps(value)[1:-1]
        if escaped != value:
            text = text.replace(escaped, "***")
    return KEY_PATTERN_RE.sub("***", text) if patterns else text


class RedactingStream:
    """Wraps a text stream (stderr) so everything written to it has keys redacted."""

    def __init__(self, inner):
        self._inner = inner

    def write(self, data):
        return self._inner.write(redact(data) if isinstance(data, str) else data)

    def __getattr__(self, name):
        return getattr(self._inner, name)


def install_redaction() -> None:
    """Redacts keys in this process's stderr. (The pipeline log and JSONL events redact themselves where they are written.)"""
    if not isinstance(sys.stderr, RedactingStream):
        sys.stderr = RedactingStream(sys.stderr)


def real_value(name: str) -> str | None:
    v = os.environ.get(name, "").strip()
    return v if v and PLACEHOLDER not in v else None


def provider_of(model: str) -> str:
    return model.split("/", 1)[0] if "/" in model else "openai"


def custom_endpoint_key(model: str) -> str:
    """The key to send to a self-chosen endpoint (`api_base`).

    When `TWINLEX_CUSTOM_API_KEY` is present in the environment, even with an empty value (the app's managed file always writes it for
    "Khác"), it is that value, or a placeholder when empty, never another provider's key. An old `.env` has no such variable: its endpoint
    keeps receiving the key of the provider the model name starts with (`OPENAI_API_KEY` for `openai/<name>`), as it always did."""
    from . import gateway

    if CUSTOM_KEY_VAR in os.environ:
        return os.environ[CUSTOM_KEY_VAR].strip() or NO_KEY_PLACEHOLDER
    provider = gateway.provider_by_prefix(provider_of(model))
    own = next((f["name"] for f in provider["fields"] if f["secret"]), None) if provider else None
    return (real_value(own) if own else None) or NO_KEY_PLACEHOLDER


def current_model(model: str, api_base: str | None = None) -> str:
    """`model`, or its successor when the provider has switched it off (`SUCCESSORS`), so a saved setting keeps working. A self-chosen
    server gives its own meaning to the name: nothing is replaced there."""
    successor = None if api_base else SUCCESSORS.get(model)
    if successor is None:
        return model
    print(f"model {model} đã bị nhà cung cấp ngừng, dùng bản thay thế {successor}", file=sys.stderr)
    return successor


def ensure_provider_key(model: str, api_base: str | None = None) -> None:
    """Fails clearly when the model cannot be called (no key, not signed in), instead of an error in the middle of the run."""
    from . import gateway

    provider = gateway.provider_by_prefix(provider_of(model))
    if provider is None:
        return  # not in the table: the gateway accepts a few more spellings, and reports a name it does not know
    is_account = provider["auth"] == "account"
    if api_base:  # a self-chosen server may not need a key
        if is_account:
            raise RuntimeError(f"model {model} dùng tài khoản {provider['label']} nên không đi cùng base URL tự chọn")
        return
    if is_account:
        state = gateway.account(provider["id"]) or {}
        if state.get("expired"):
            raise RuntimeError(f"phiên đăng nhập {provider['label']} đã hết hạn (model {model}): hãy đăng nhập lại")
        if not state.get("signed_in"):
            raise RuntimeError(f"chưa đăng nhập {provider['label']} (model {model})")
        return
    if missing := missing_key(provider):
        raise RuntimeError(f"thiếu key cho model {model}: đặt {missing} trong .env hoặc môi trường (xem .env.example)")


def missing_key(provider: dict) -> str | None:
    """The variables to set before `provider` (a row of `gateway.providers`) can be called with a key; None when it already can."""
    sets = provider["required_sets"]
    if not sets or any(all(real_value(name) for name in names) for names in sets):
        return None
    if provider["id"] == "openrouter":
        for legacy in LEGACY_KEY_VARS:
            if value := real_value(legacy):
                os.environ["OPENROUTER_API_KEY"] = value
                return None
    return ", hoặc ".join(" + ".join(names) for names in sets)


def load_env_file(path: Path) -> list[str]:
    """Loads KEY=value lines from the file into os.environ, without overwriting existing variables. Returns the names loaded."""
    loaded = []
    if not path.is_file():
        return loaded
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        m = ENV_LINE.match(line)
        if not m:
            continue
        key, value = m.group(1), m.group(2)
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        if key not in os.environ:
            os.environ[key] = value
            loaded.append(key)
    return loaded


@dataclass
class Settings:
    model: str = DEFAULT_MODEL
    review_model: str | None = None
    glossary_model: str | None = None
    api_base: str | None = None
    qps: float = 8.0
    workers: int = 16
    merge_batches: int = 3

    @classmethod
    def from_env(cls, env_file: Path | None = None, **overrides) -> "Settings":
        if env_file is not None:
            load_env_file(env_file)
        s = cls(
            model=os.environ.get("TWINLEX_MODEL", DEFAULT_MODEL),
            review_model=os.environ.get("TWINLEX_REVIEW_MODEL") or None,
            glossary_model=os.environ.get("TWINLEX_GLOSSARY_MODEL") or None,
            api_base=os.environ.get("TWINLEX_API_BASE") or None,
            qps=float(os.environ.get("TWINLEX_QPS", "8")),
            workers=int(os.environ.get("TWINLEX_WORKERS", "16")),
            merge_batches=int(os.environ.get("TWINLEX_MERGE_BATCHES", "3")),
        )
        for k, v in overrides.items():
            if v is not None:
                setattr(s, k, v)
        chosen = (s.model, s.review_model or s.model, s.glossary_model or s.model)
        current = {m: current_model(m, s.api_base) for m in dict.fromkeys(chosen)}  # each model once: one notice, one check
        s.model, s.review_model, s.glossary_model = (current[m] for m in chosen)
        for m in dict.fromkeys(current.values()):
            ensure_provider_key(m, s.api_base)
        return s
