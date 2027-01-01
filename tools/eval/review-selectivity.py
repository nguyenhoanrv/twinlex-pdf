"""Measure how much the rule "only review passages that have digits or are long" saves, and how many useful edits it misses.

Reads the `status: items` lines in review.jsonl (each reviewed passage has its source length, a flag for real digits and a flag
for whether it was edited), so run it on the log of a real translation (or of a stub run to get the length distribution, in
which case the edit counts are always 0).

Usage:  uv run --project tools/eval python tools/eval/review-selectivity.py /tmp/cost/final-bert/review.jsonl [...]
Each row is a length threshold T: passages WITHOUT digits and shorter than T characters would not be reviewed.
The "tiết kiệm" (saved) column is the share of source characters that need no review (roughly the share of the review pass's input
tokens); "sửa bị bỏ lỡ" (missed edits) is the number of accepted edits inside the skipped passages. A threshold is worth adopting when it
saves over 20% while missing at most 10%.
"""
import json
import sys
from pathlib import Path

THRESHOLDS = (0, 80, 150, 250, 400, 10**9)  # 10**9: skip review of every passage without digits


def load_items(paths: list[str]) -> list[dict]:
    items = []
    for path in paths:
        for line in Path(path).read_text(encoding="utf-8").splitlines():
            record = json.loads(line)
            if record.get("status") == "items":
                items += record["items"]
    return items


def main(paths: list[str]) -> int:
    if not paths:
        print(__doc__)
        return 2
    items = load_items(paths)
    if not items:
        print("review.jsonl không có dòng status=items (chạy bằng bản twinlex có ghi log từng đoạn).")
        return 1
    total_chars = sum(i["src_chars"] for i in items) or 1
    useful = sum(i["changed"] for i in items)
    print(f"{len(items)} đoạn đã soát, {total_chars} ký tự nguồn, {sum(i['has_digit'] for i in items)} đoạn có chữ số, {useful} sửa được chấp nhận")
    print("| ngưỡng T (ký tự) | đoạn bỏ qua | tiết kiệm | sửa bị bỏ lỡ |")
    print("|---|---|---|---|")
    for t in THRESHOLDS:
        skipped = [i for i in items if not i["has_digit"] and i["src_chars"] < t]
        missed = sum(i["changed"] for i in skipped)
        label = "mọi đoạn không có số" if t == 10**9 else str(t)
        saved = sum(i["src_chars"] for i in skipped) / total_chars
        missed_text = f"{missed}/{useful}" + (f" ({missed / useful:.0%})" if useful else "")
        print(f"| {label} | {len(skipped)}/{len(items)} | {saved:.1%} | {missed_text} |")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
