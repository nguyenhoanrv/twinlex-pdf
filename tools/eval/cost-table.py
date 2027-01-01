"""Print a Markdown table of minutes and USD per pass from one or more twinlex result.json files.

Usage:  uv run --project tools/eval python tools/eval/cost-table.py /tmp/cost/base-bert/result.json /tmp/cost/base-att/result.json
Minute columns: OCR, pass 0 (glossary), translation (draft and review run interleaved, so they share one time), total.
USD columns: each pass and the total; "?" is a pass with an unknown price, "-" is a pass that made no calls.
"""
import json
import sys
from pathlib import Path

HEADER = ["tài liệu", "trang", "phút OCR", "phút lượt 0", "phút dịch", "phút tổng", "USD lượt 0", "USD nháp", "USD soát", "USD tổng", "token vào", "token ra"]


def minutes(seconds) -> str:
    return "-" if seconds is None else f"{seconds / 60:.1f}"


def usd(usage: dict | None) -> str:
    if not usage or not usage.get("calls"):
        return "-"
    cost = usage.get("cost_usd")
    return "?" if cost is None else f"{cost:.4f}"


def pages_of(result: dict) -> str:
    return result.get("pages") or str(result.get("total_pages", "?"))


def row_of(path: Path) -> list[str]:
    r = json.loads(path.read_text(encoding="utf-8"))
    usage = r.get("usage") or {}
    timing = r.get("timing") or {}
    total = r.get("cost_usd")
    return [
        Path(r.get("input", path.parent.name)).stem, pages_of(r),
        minutes(timing.get("ocr_s")), minutes(timing.get("glossary_s")), minutes(timing.get("translate_s")), minutes(r.get("elapsed_s")),
        usd(usage.get("glossary")), usd(usage.get("draft")), usd(usage.get("review")), "?" if total is None else f"{total:.4f}",
        str(sum(u.get("prompt_tokens", 0) for u in usage.values())), str(sum(u.get("completion_tokens", 0) for u in usage.values())),
    ]


def main(paths: list[str]) -> int:
    if not paths:
        print(__doc__)
        return 2
    rows = [row_of(Path(p)) for p in paths]
    print("| " + " | ".join(HEADER) + " |")
    print("|" + "|".join("---" for _ in HEADER) + "|")
    for row in rows:
        print("| " + " | ".join(row) + " |")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
