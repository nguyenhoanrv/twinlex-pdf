"""Configuration: environment variables and the .env file.

Models use LiteLLM syntax, for example `openrouter/deepseek/deepseek-chat`, `anthropic/claude-sonnet-4-5`,
`gemini/gemini-2.5-pro`, `openai/gpt-4o`, or `openai/<name>` plus TWINLEX_API_BASE for a self-chosen
OpenAI-compatible server (Ollama, LM Studio...). Keys go in each provider's environment variable following the
LiteLLM convention: OPENROUTER_API_KEY, ANTHROPIC_API_KEY, GEMINI_API_KEY, OPENAI_API_KEY, DEEPSEEK_API_KEY...

twinlex's own variables:
  TWINLEX_MODEL         translation model (default openrouter/deepseek/deepseek-chat)
  TWINLEX_REVIEW_MODEL  model for the review pass (default = translation model)
  TWINLEX_GLOSSARY_MODEL model for pass 0 glossary extraction, a cheap model can be chosen (default = translation model)
  TWINLEX_API_BASE      base URL for a self-chosen OpenAI-compatible server
  TWINLEX_QPS           requests per second to the provider, also the number of translation requests run in parallel (default 8)
  TWINLEX_MERGE_BATCHES how many of BabelDOC's batches may share one LLM call (default 3; 1 sends each batch on its own)
  TWINLEX_WORKERS       parallel threads for pass 0 glossary extraction and for the contents pages (default 16)
  TWINLEX_PROVIDER_SORT for OpenRouter models: pick providers by throughput (default), latency or price;
                              default lets OpenRouter split as before (see llm.provider_routing)
"""

import json
import os
import re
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


@dataclass(frozen=True)
class Provider:
    """One row of the provider table, the only place that lists providers (the app builds its screens from `catalog`)."""

    id: str
    label: str
    prefix: str  # LiteLLM model prefix
    key_var: str
    requires_key: bool
    needs_base_url: bool
    default_model: str | None
    # Base URL to list models live over the OpenAI-compatible route; None when LiteLLM has its own model-info class (or no fixed URL)
    models_base: str | None
    live_only: bool  # the price table does not list this provider's models: list them live


PROVIDERS = (
    Provider("openrouter", "OpenRouter", "openrouter", "OPENROUTER_API_KEY", True, False, DEFAULT_MODEL, None, True),
    Provider("openai", "OpenAI", "openai", "OPENAI_API_KEY", True, False, "openai/gpt-4o-mini", None, False),
    Provider("anthropic", "Anthropic", "anthropic", "ANTHROPIC_API_KEY", True, False, "anthropic/claude-haiku-4-5", None, False),
    Provider("gemini", "Google Gemini", "gemini", "GEMINI_API_KEY", True, False, "gemini/gemini-2.5-flash", None, False),
    Provider(
        "deepseek", "DeepSeek", "deepseek", "DEEPSEEK_API_KEY", True, False, "deepseek/deepseek-chat", "https://api.deepseek.com/v1", False
    ),
    Provider("groq", "Groq", "groq", "GROQ_API_KEY", True, False, "groq/openai/gpt-oss-20b", "https://api.groq.com/openai/v1", False),
    Provider(
        "mistral", "Mistral", "mistral", "MISTRAL_API_KEY", True, False, "mistral/mistral-small-latest", "https://api.mistral.ai/v1", False
    ),
    Provider("other", "Khác (tương thích OpenAI)", "openai", CUSTOM_KEY_VAR, False, True, None, None, True),
)
# Key variable per provider (LiteLLM model prefix -> variable name); "other" has none because its prefix is OpenAI's
PROVIDER_KEY_VARS = {p.prefix: p.key_var for p in PROVIDERS if p.id != "other"}
# Variable names of the old spike scripts: accepted as a fallback key source for OpenRouter
LEGACY_KEY_VARS = ("PDF2ZH_OPENAI_COMPATIBLE_API_KEY", "PDF2ZH_TERM_OPENAI_COMPATIBLE_API_KEY")


SECRET_NAME_RE = re.compile(r"(?:API_KEY|API_TOKEN|ACCESS_KEY|SECRET|TOKEN)$", re.I)
KEY_PATTERN_RE = re.compile(r"\b(?:sk-[A-Za-z0-9_\-]{8,}|Bearer\s+[A-Za-z0-9._\-]{12,})")
MIN_SECRET_LEN = 6


def secret_values() -> list[str]:
    """Values of environment variables named like `*_API_KEY`, longest first (a long value is replaced before a value inside it)."""
    found = {
        v.strip() for k, v in os.environ.items() if SECRET_NAME_RE.search(k) and len(v.strip()) >= MIN_SECRET_LEN and PLACEHOLDER not in v
    }
    return sorted(found, key=len, reverse=True)


def redact(text: str, patterns: bool = True) -> str:
    """Redacts every `*_API_KEY` value and (when `patterns`) key-like strings (`sk-...`, `Bearer ...`) in `text`: a provider's 401 or 402
    error can contain part of the key.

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
    import sys

    if not isinstance(sys.stderr, RedactingStream):
        sys.stderr = RedactingStream(sys.stderr)


def real_value(name: str) -> str | None:
    v = os.environ.get(name, "").strip()
    return v if v and PLACEHOLDER not in v else None


def custom_endpoint_key(api_base: str | None) -> str | None:
    """The key to send to a self-chosen endpoint, or None to let LiteLLM pick the provider's key from the environment as before.

    Strict only when `api_base` is set and `TWINLEX_CUSTOM_API_KEY` is present in the environment, even with an empty value
    (the app's managed file always writes it for "Khác"): then it is that value, or a placeholder when empty, never another
    provider's key. An old `.env` has no such variable, so its behavior does not change."""
    if not api_base or CUSTOM_KEY_VAR not in os.environ:
        return None
    return os.environ[CUSTOM_KEY_VAR].strip() or NO_KEY_PLACEHOLDER


def provider_of(model: str) -> str:
    return model.split("/", 1)[0] if "/" in model else "openai"


def ensure_provider_key(model: str) -> None:
    """Fails clearly when the provider's key is missing, instead of a 401 error deep inside pdf2zh_next."""
    var = PROVIDER_KEY_VARS.get(provider_of(model))
    if var is None:
        return  # unknown provider: let LiteLLM check it
    if real_value(var):
        return
    if var == "OPENROUTER_API_KEY":
        for legacy in LEGACY_KEY_VARS:
            if real_value(legacy):
                os.environ[var] = real_value(legacy)  # type: ignore[arg-type]
                return
    raise RuntimeError(f"thiếu key cho model {model}: đặt {var} trong .env hoặc môi trường (xem .env.example)")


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
        s.review_model = s.review_model or s.model
        s.glossary_model = s.glossary_model or s.model
        if not s.api_base:  # a self-chosen server may not need a key
            for m in (s.model, s.review_model, s.glossary_model):
                ensure_provider_key(m)
        return s
