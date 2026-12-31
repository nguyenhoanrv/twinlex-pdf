"""The run ledger `runs.jsonl` in the output folder: each translation, append or rebuild (failed and cancelled ones included) writes
exactly one line.

`result.json` is overwritten after every rebuild or append, and a failed run keeps no cost, so the app's Statistics and estimates read
this ledger. The file is only appended to, never deleted or rewritten. A run rejected right at input validation (for example a rebuild
with no translation yet, or appending pages already translated) writes nothing. Each line:
  run_id, kind (translate|append|rebuild), status (ok|error|cancelled), started_at, finished_at, model, review_model (null with review
  off), pages (the run's page string, 1-based), page_count, chars (text-layer characters of those pages, the unit of the counter in
  ocr.py), usage {glossary, draft, review} (per pass: prompt_tokens, completion_tokens, calls, cost_usd, billing), cost_usd (null when
  some pass has an unknown price or used a plan), billing (`plan` when some pass was paid by a subscription, else `api`), timing (ocr_s,
  glossary_s, translate_s, map_s always present, null when that step did not run; plus the other measured steps), reviewed_items,
  changed_items, download_s (only when the run first downloaded files it needs: that part of finished_at - started_at is not translation).

Shape of a line: packages/contracts/schema/runs.schema.json (model `contracts.runs.RunRecord`). Lines are built by hand, not through
`contracts_io.dump`: `cost_usd` is the integer `0` while no pass has called the LLM, which the model would write as `0.0`.
"""

import json
import os
import secrets
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any, Literal

from .contracts_io import RunResult, result_data

LEDGER_FILE = "runs.jsonl"
KINDS = ("translate", "append", "rebuild")
PASSES = ("glossary", "draft", "review")
TIMING_KEYS = ("ocr_s", "glossary_s", "translate_s", "map_s")


NO_USAGE = {"prompt_tokens": 0, "completion_tokens": 0, "calls": 0, "cost_usd": 0.0, "billing": "api"}  # of a pass that made no call


def now_iso() -> str:
    return datetime.now().astimezone().isoformat(timespec="seconds")


def new_run_id() -> str:
    """Run id: the start time (sortable) plus a random part so two runs in the same second do not collide."""
    return f"{datetime.now():%Y%m%dT%H%M%S}-{secrets.token_hex(3)}"


def usage_of(llms: dict[str, Any]) -> tuple[dict[str, dict], float | None]:
    """(per-pass usage, total USD) of the `LLM`s. A pass with no calls does not count; if some pass has an unknown price the total is None.

    Reads `usage` without taking the LLM's lock (`_throttle` sleeps while holding it); every addition to `usage` already happens under
    the lock, so the numbers only grow."""
    usage = {name: llm.usage_report() for name, llm in llms.items()}
    costs = [u["cost_usd"] for u in usage.values() if u["calls"]]
    return usage, None if any(c is None for c in costs) else round(sum(costs), 6)


def billing_of(usage: dict[str, dict]) -> Literal["api", "plan"]:
    """`plan` when some pass was paid by a subscription: a null cost then means "no price of its own", not "unknown"."""
    return "plan" if any(u["calls"] and u.get("billing") == "plan" for u in usage.values()) else "api"


@dataclass
class Run:
    """One run of the `translate` command, from its start to its ledger line. `home` is the real output folder (an append or rebuild runs
    inside a temporary folder, but the ledger, the partial work and `result.json` belong to `home`)."""

    kind: str
    home: Path | None
    model: str | None = None
    review_model: str | None = None
    fresh: bool = False  # "Retranslate from scratch" ("Dịch lại từ đầu", --ignore-cache): drop the previous run's partial work
    run_id: str = field(default_factory=new_run_id)
    started_at: str = field(default_factory=now_iso)
    llms: dict[str, Any] = field(default_factory=dict)  # glossary, draft, review: set when the inner run creates the LLMs
    result: RunResult | dict[str, Any] | None = None  # the inner run's result (timing, proxy_stats); tests assign a dict directly
    pages: str = ""
    page_count: int = 0
    chars: int = 0
    resume: Any = None  # the run's ResumeStore, once opened
    download_s: float = 0.0  # time spent in the `prepare` stage
    started: bool = False  # passed input validation and started work; a run rejected before that is not written to the ledger

    def cost(self) -> float | None:
        return usage_of(self.llms)[1]

    def record(self, status: str) -> dict:
        usage, cost = usage_of(self.llms)
        result = result_data(self.result) if isinstance(self.result, RunResult) else self.result or {}
        timing: dict[str, float | None] = {k: v for k, v in (result.get("timing") or {}).items() if isinstance(v, (int, float))}
        for key in TIMING_KEYS:
            timing.setdefault(key, None)
        stats = result.get("proxy_stats") or {}
        return {
            "run_id": self.run_id,
            "kind": self.kind,
            "status": status,
            "source_lang": result.get("source_lang") or "en",
            "started_at": self.started_at,
            "finished_at": now_iso(),
            "model": self.model,
            "review_model": self.review_model,
            "pages": self.pages,
            "page_count": self.page_count,
            "chars": self.chars,
            "usage": {name: usage.get(name, dict(NO_USAGE)) for name in PASSES},
            "cost_usd": cost,
            "billing": billing_of(usage),
            "timing": timing,
            "reviewed_items": int(stats.get("reviewed_items", 0)),
            "changed_items": int(stats.get("changed_items", 0)),
            **({"download_s": round(self.download_s, 1)} if self.download_s else {}),
        }

    def write(self, status: str) -> dict | None:
        """Appends one line to `home/runs.jsonl`. A run rejected right at input validation (nothing done, nothing spent) writes nothing."""
        if not self.started or self.home is None or not self.home.is_dir():
            return None
        record = self.record(status)
        line = (json.dumps(record, ensure_ascii=False) + "\n").encode("utf-8")
        fd = os.open(self.home / LEDGER_FILE, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o644)
        try:
            os.write(fd, line)  # a single O_APPEND write: the line does not interleave with other writes
        finally:
            os.close(fd)
        return record
