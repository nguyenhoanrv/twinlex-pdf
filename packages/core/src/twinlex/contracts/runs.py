# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from pydantic import BaseModel, ConfigDict, Field, StrictFloat, StrictInt, StrictStr
from typing import Annotated, Literal


class PassUsage(BaseModel):
    """
    Usage of one LLM pass (`LLM.usage_report`).
    """

    model_config = ConfigDict(
        extra="allow",
    )
    prompt_tokens: Annotated[StrictInt, Field(ge=0)]
    completion_tokens: Annotated[StrictInt, Field(ge=0)]
    calls: Annotated[StrictInt, Field(ge=0)]
    cost_usd: StrictFloat | None = None
    """
    Always written; null when a call has no known price (neither the provider nor the catalog has one) or was paid by a plan.
    """
    billing: Literal["api", "plan"] | None = None
    """
    Always written since 2026-12-24, missing before (then `api`): who paid the calls of this pass, an API key or a subscription (`plan`; then `cost_usd` is null because such a call has no price of its own).
    """


class RunRecord(BaseModel):
    """
    One line of `<out>/runs.jsonl`, the run ledger (`runs.py`): one line per translate, append or rebuild run, including failed and cancelled ones; only appended to. Read by Rust (`parse_runs`, line by line: a broken line is skipped) for the Statistics screen and the estimates. Keys in the order `Run.record` writes them. Fields Rust reads as optional are not required even when always written.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    run_id: StrictStr
    """
    Start time plus a random part, e.g. `20261127T214200-e55ce2`.
    """
    kind: Literal["translate", "append", "rebuild"]
    status: Literal["ok", "error", "cancelled"]
    source_lang: Literal["en", "ja"] | None = None
    """
    Always written; missing in lines written before 2026-11-27 (then English).
    """
    started_at: StrictStr
    """
    ISO 8601 with offset.
    """
    finished_at: StrictStr
    """
    ISO 8601 with offset.
    """
    model: StrictStr | None = None
    """
    Always written, may be null.
    """
    review_model: StrictStr | None = None
    """
    Always written; null when the review pass is off.
    """
    pages: StrictStr
    """
    Pages of this run (1-based `--pages` string).
    """
    page_count: Annotated[StrictInt, Field(ge=0, le=4294967295)]
    chars: Annotated[StrictInt, Field(ge=0)]
    """
    Characters of the text layer of those pages (the counter of `ocr.py`).
    """
    usage: dict[str, PassUsage]
    """
    Always the three passes `glossary`, `draft`, `review` (all zero when a pass made no call).
    """
    cost_usd: StrictFloat | None = None
    """
    Always written; null when a pass has an unknown price or was paid by a plan.
    """
    billing: Literal["api", "plan"] | None = None
    """
    Always written since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription.
    """
    timing: dict[str, StrictFloat | None]
    """
    Seconds per step: `ocr_s`, `glossary_s`, `translate_s`, `map_s` always present (null when the step did not run), plus any other measured step.
    """
    reviewed_items: Annotated[StrictInt, Field(ge=0)]
    changed_items: Annotated[StrictInt, Field(ge=0)]
    download_s: Annotated[StrictFloat | None, Field(ge=0.0)] = None
    """
    Only when the run first downloaded files it needs (stage `prepare`): seconds of `finished_at` - `started_at` that say nothing about the speed of translating.
    """
