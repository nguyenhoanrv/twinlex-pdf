"""LLM calls through the model gateway (gateway.py): one class shared by pass 0, the review proxy and the evaluator.

Rate limits by QPS (thread-safe), retries on network errors and rate limits, counts tokens and money spent. The gateway reports the cost of
each call: what the provider billed, else the price in its catalog, else null for "unknown"; a call paid by a plan has no price of its own.
"""

import asyncio
import contextlib
import json
import os
import sys
import threading
import time
from collections.abc import AsyncGenerator, AsyncIterator
from typing import Any

import httpx

from . import gateway
from .config import redact

# The run cannot go on, whatever is asked next: the key or sign-in is refused, the plan's quota or the money is used up, or there is no
# gateway to call. Every other error concerns one request.
STOP_CODES = frozenset({"auth", "plan_limit", "billing", "gateway"})
# Trying the same request again gives the same answer
FINAL_CODES = STOP_CODES | {"bad_request", "gateway_token"}
# The answer was cut at the length limit. Like `bad_request`, it is about one request's content: asking again gives the same
TRUNCATED = "truncated"
REFUSED_CONTENT_CODES = frozenset({"bad_request", TRUNCATED})


class LLMError(RuntimeError):
    """A failed model call. `code` is the gateway's error code (packages/gateway/README.md), or `gateway` when there is no gateway."""

    def __init__(self, message: str, code: str | None = None, retry_after: float | None = None):
        super().__init__(message)
        self.code = code
        self.retry_after = retry_after


def stops_run(e: BaseException) -> bool:
    """Whether the whole run has to end with this error instead of going on without the answer."""
    return isinstance(e, LLMError) and e.code in STOP_CODES


PROVIDER_SORT_VAR = "TWINLEX_PROVIDER_SORT"
PROVIDER_SORTS = ("throughput", "latency", "price")
# A 429 error is retried longer than other errors (2, 4, 8, 16, 30 s): giving up early leaves that paragraph in English in BabelDOC's
# translation
RATE_LIMIT_RETRIES = 6
RATE_LIMIT_MAX_WAIT_S = 30
CONNECT_TIMEOUT_S = 10
GATEWAY_TIMEOUT_S = 600.0  # the gateway's own default


def check_provider_sort(model: str, api_base: str | None) -> None:
    """Refuses a wrong `TWINLEX_PROVIDER_SORT` before the run starts; the gateway applies the value (default throughput).

    The same model on OpenRouter is served by several providers at very different speeds (measured 2026-11-24 with deepseek-chat: one
    at about 26 tokens/s, another at 70-135 tokens/s, with nearly the same price per call), while OpenRouter's default split picks among
    them at random. The translation passes mostly wait for output tokens, so picking the fastest one shortens every pass without changing
    the model. The value "default" (or empty) lets OpenRouter split as before; providers other than OpenRouter and self-chosen servers
    (`api_base`) are not affected."""
    if not model.startswith("openrouter/") or api_base:
        return
    sort = os.environ.get(PROVIDER_SORT_VAR, "").strip().lower()
    if sort not in ("", "default", *PROVIDER_SORTS):
        raise LLMError(f"{PROVIDER_SORT_VAR}={sort!r} không hợp lệ: dùng {', '.join(PROVIDER_SORTS)} hoặc default")


def _timeout() -> httpx.Timeout:
    """The gateway gives a call up after TWINLEX_GATEWAY_TIMEOUT_S without a sign from the provider, but an answer that keeps coming may
    take longer in total, and nothing of it is seen here before its end."""
    try:
        limit = float(os.environ.get(gateway.TIMEOUT_VAR, ""))
    except ValueError:
        limit = 0.0
    return httpx.Timeout(CONNECT_TIMEOUT_S, read=3 * (limit if limit > 0 else GATEWAY_TIMEOUT_S))


# trust_env=False: a proxy set for the system must not get the calls to 127.0.0.1. No connection limit: the callers limit themselves.
# verify=False: the gateway speaks plain http on the loopback, and loading certificates that are never used takes 26 ms per client.
_HTTP_OPTIONS: dict[str, Any] = {
    "trust_env": False,
    "verify": False,
    "limits": httpx.Limits(max_connections=None, max_keepalive_connections=32),
}
_http = httpx.Client(**_HTTP_OPTIONS)


def _error_of(error: object, status: int | None = None) -> LLMError:
    """The gateway's error object as an exception. The text keeps the code and the HTTP status: the app explains errors by them."""
    error = error if isinstance(error, dict) else {}
    code = str(error.get("code") or "internal")
    shown = f"{code}, HTTP {status}" if status else code
    wait = error.get("retry_after")
    return LLMError(
        redact(f"{error.get('message') or 'cổng model trả lỗi không có nội dung'} ({shown})"),
        code,
        float(wait) if isinstance(wait, (int, float)) else None,
    )


def _lost(e: httpx.HTTPError) -> LLMError:
    return LLMError(f"mất kết nối với cổng model: {redact(str(e)) or type(e).__name__} (network)", "network")


def _json(text: str | bytes) -> dict[str, Any]:
    try:
        data = json.loads(text)
    except ValueError:
        data = None
    if not isinstance(data, dict):
        raise LLMError("cổng model trả lời không phải JSON (internal)", "internal")
    return data


class LLM:
    def __init__(self, model: str, qps: float = 4.0, api_base: str | None = None, retries: int = 3):
        check_provider_sort(model, api_base)
        self.model = model
        self.api_base = api_base
        self.retries = retries
        self.min_interval = 1.0 / qps if qps > 0 else 0.0
        self._last = 0.0
        self._lock = threading.Lock()
        self._alock: asyncio.Lock | None = None  # created on first use so it belongs to the running event loop
        self._alast = 0.0
        self.usage = {"prompt_tokens": 0, "completion_tokens": 0, "calls": 0, "cost_usd": 0.0}
        self.failed_calls = 0  # number of `ask` calls skipped because of provider errors
        self.cost_known = True  # false once at least one call has an unknown price, or was paid by a plan
        self.billing = "api"  # `plan` once a call was paid by a subscription

    def _throttle(self):
        with self._lock:
            wait = self.min_interval - (time.monotonic() - self._last)
            if wait > 0:
                time.sleep(wait)
            self._last = time.monotonic()

    async def _athrottle(self) -> None:
        """Rate limit for the async path: sleeps with asyncio.sleep, without blocking the loop the way `_throttle` would."""
        if self._alock is None:
            self._alock = asyncio.Lock()
        async with self._alock:
            wait = self.min_interval - (time.monotonic() - self._alast)
            if wait > 0:
                await asyncio.sleep(wait)
            self._alast = time.monotonic()

    def _request(self, messages: list[dict], **params) -> dict[str, Any]:
        """Arguments of the HTTP call; starts the gateway if it is not running."""
        try:
            running = gateway.connect(self.model, self.api_base)
        except gateway.GatewayError as e:
            raise LLMError(str(e), "gateway") from e
        body = {"model": self.model, "messages": messages, **params}
        if self.api_base:
            body["base_url"] = self.api_base
        return {
            "url": f"{running.base_url}/v1/chat/completions",
            "headers": {"Authorization": f"Bearer {running.token}"},
            "json": body,
            "timeout": _timeout(),
        }

    def _count(self, usage: object) -> dict[str, Any]:
        """Adds one call's usage to the totals; returns it as {prompt_tokens, completion_tokens, cost_usd, billing}, cost None if
        unknown."""
        u = usage if isinstance(usage, dict) else {}
        cost = u.get("cost")
        cost = float(cost) if isinstance(cost, (int, float)) else None
        call = {
            "prompt_tokens": int(u.get("prompt_tokens") or 0),
            "completion_tokens": int(u.get("completion_tokens") or 0),
            "cost_usd": None if cost is None else round(cost, 6),
            "billing": "plan" if u.get("billing") == "plan" else "api",
        }
        with self._lock:
            self.usage["calls"] += 1
            self.usage["prompt_tokens"] += call["prompt_tokens"]
            self.usage["completion_tokens"] += call["completion_tokens"]
            if call["billing"] == "plan":
                self.billing = "plan"
            if cost is None:
                self.cost_known = False
            else:
                self.usage["cost_usd"] = round(self.usage["cost_usd"] + cost, 6)
        return call

    async def _stream(self, request: dict[str, Any]) -> AsyncGenerator[dict, None]:
        """The chunks of one streamed answer. An answer that ends without `[DONE]` was cut off: that is an error, not a short answer."""
        async with httpx.AsyncClient(**_HTTP_OPTIONS) as client, client.stream("POST", **request) as response:
            if response.status_code != 200:
                raise _error_of(_json(await response.aread()).get("error"), response.status_code)
            async for line in response.aiter_lines():
                if not line.startswith("data:"):
                    continue
                data = line[5:].strip()
                if data == "[DONE]":
                    return
                chunk = _json(data)
                if "error" in chunk:
                    raise _error_of(chunk["error"])
                yield chunk
        raise LLMError("câu trả lời bị ngắt giữa chừng (network)", "network")

    async def astream(self, messages: list[dict], temperature: float = 0.2, max_tokens: int | None = None) -> AsyncIterator[dict]:
        """Streams the answer. Yields {"delta": text} for each text piece, then {"usage": {...}} at the end (cost is None if the price is
        unknown).

        Retries only while no text has come out yet (a network error when opening the connection). Cancelling the task closes the
        connection, which makes the gateway cancel the provider's call, so no extra tokens are billed."""
        params = {"temperature": temperature, "stream": True, **({"max_tokens": max_tokens} if max_tokens else {})}
        usage: object = None
        for attempt in range(self.retries):
            await self._athrottle()
            started = False
            try:
                request = await asyncio.to_thread(lambda: self._request(messages, **params))  # may have to start the gateway
                async with contextlib.aclosing(self._stream(request)) as chunks:  # cancelled midway: hang up at once
                    async for chunk in chunks:
                        usage = chunk.get("usage") or usage
                        for choice in chunk.get("choices") or []:
                            text = (choice.get("delta") or {}).get("content")
                            if text:
                                started = True
                                yield {"delta": text}
                break
            except (LLMError, httpx.HTTPError) as e:
                error = _lost(e) if isinstance(e, httpx.HTTPError) else e
                if started or error.code in FINAL_CODES or attempt == self.retries - 1:
                    raise error from e
                await asyncio.sleep(2 * (attempt + 1))
        yield {"usage": self._count(usage)}

    def _post(self, request: dict[str, Any]) -> dict[str, Any]:
        try:
            response = _http.post(**request)
        except httpx.HTTPError as e:
            raise _lost(e) from e
        answer = _json(response.content)
        if response.status_code != 200:
            raise _error_of(answer.get("error"), response.status_code)
        return answer

    def complete(self, messages: list[dict], temperature: float = 0.0, *, allow_truncated: bool = False, **kwargs) -> tuple[str, dict]:
        """Returns (content, usage). Raises LLMError once the retries are used up, and `truncated` when the answer was cut at the model's
        length limit: half a translation reads as a whole one. `allow_truncated` is for a caller that does not use the text."""
        params = {k: v for k, v in kwargs.items() if k in ("max_tokens", "top_p") and v is not None}
        attempt = 0
        while True:
            self._throttle()
            try:
                answer = self._post(self._request(messages, temperature=temperature, **params))
                break
            except LLMError as e:
                limited = self.retries > 1 and e.code == "rate_limit"
                if e.code in FINAL_CODES or attempt >= (RATE_LIMIT_RETRIES if limited else self.retries) - 1:
                    raise
                wait = max(2 ** (attempt + 1), e.retry_after or 0) if limited else 2 * (attempt + 1)
                time.sleep(min(RATE_LIMIT_MAX_WAIT_S, wait))
                attempt += 1
        call = self._count(answer.get("usage"))
        try:
            choice = answer["choices"][0]
            text = choice["message"]["content"] or ""
        except (KeyError, IndexError, TypeError) as e:
            raise LLMError("cổng model trả lời thiếu nội dung (internal)", "internal") from e
        if choice.get("finish_reason") == "length" and not allow_truncated:
            raise LLMError("câu trả lời bị cắt vì chạm giới hạn độ dài của model (truncated)", TRUNCATED)
        return text, {"prompt_tokens": call["prompt_tokens"], "completion_tokens": call["completion_tokens"]}

    def usage_report(self) -> dict:
        """A copy of `usage` to write to result.json, with who paid (`billing`); `cost_usd` is null when some call has an unknown price or
        was paid by a plan."""
        report = {**self.usage, "billing": self.billing}
        if not self.cost_known:
            report["cost_usd"] = None
        return report

    def ask(self, prompt: str, temperature: float = 0.0) -> str:
        """One question, one answer; on error prints to stderr and returns an empty string (for steps that tolerate gaps). An error that
        stops the run is raised."""
        try:
            return self.complete([{"role": "user", "content": prompt}], temperature=temperature)[0]
        except LLMError as e:
            if stops_run(e):
                raise
            with self._lock:
                self.failed_calls += 1
            print(f"  lỗi LLM, bỏ qua: {e}", file=sys.stderr)
            return ""
