"""Machine check of the scientific-writing rules on the sample-passage translations: hedging strength kept, both senses of "we",
Figure/Table references.

  uv run --project tools/eval python tools/eval/style-check.py tools/eval/outputs/<name>.json [--source-lang en|ja]

Reads `tools/eval/passages.json` (source text) and a result file of `blind-eval.py translate` (the `translations` key). Only
passages labelled in LABELS are checked. The rules check by keyword, so they can misfire: a failing passage must be read by hand
before it is counted as a translation error.

Labels:
  hedge      the number of Vietnamese hedges is not lower than the source's; no overclaiming word the source does not have
  we-author  "we" is the author group: "chúng tôi" present, "chúng ta" absent
  we-reader  "we" means people in general or draws the reader in: "chúng ta", "ta", "con người" or "mọi người" present
  refs       every Figure/Fig./Table/Eq./Section N reference in the source has exactly one matching Hình/Bảng/Phương trình/Mục N,
             and the translation has no Figure/Fig./Table/Equation left

Exits with code 1 when a labelled passage fails.
"""
import argparse
import json
import re
import sys
from pathlib import Path

EVAL = Path(__file__).resolve().parent

LABELS = {
    "en": {
        "att-abstract": ["we-author"],
        "bert-abstract": ["we-author"],
        "bert-argue": ["we-author"],
        "att-observe": ["hedge", "we-author", "refs"],
        "st-abs-concl": ["hedge"],
        "st-intro-light": ["hedge"],
        "st-aims": ["we-author"],
        "st-assoc-fig": ["refs"],
        "st-sleep-fig": ["refs"],
        "st-disc-income": ["hedge"],
        "st-disc-trial": ["hedge"],
        "st-limits-cause": ["hedge", "we-author"],
        "st-findings": ["hedge"],
        "st-concl-we": ["hedge", "we-reader"],
    },
    "ja": {
        "ja-936-labor": ["hedge"],
        "ja-936-quality": ["hedge", "refs"],
        "ja-936-fig": ["hedge", "refs"],
        "ja-936-mia": ["hedge", "refs"],
        "ja-1746-pattern": ["hedge"],
        "ja-1746-table": ["refs"],
        "ja-1746-role": ["hedge"],
        "ja-1746-halluc": ["hedge"],
    },
}

# Hedges of the source and of the translation (split on word boundaries, longer phrases first so nothing is counted twice)
SOURCE_HEDGES = {
    "en": r"\b(?:may|might|could|suggest\w*|likely|possib\w*|appear\w*|perhaps|potential\w*|cannot (?:exclude|support))\b",
    "ja": r"かもしれない|と考えられる|可能性|示唆|と思われる|であろう|だろう",
}
VI_HEDGES = r"được cho là|không thể chứng minh|chưa thể chứng minh|nhiều khả năng|có khả năng|có thể|có lẽ|khả năng|cho thấy|gợi ý|dường như|có vẻ|tiềm năng|chưa thể|chưa đủ|không thể loại trừ|không thể kết luận"
# Overclaiming words: only valid when the source has the matching word
OVERCLAIMS = {
    "en": {
        "chứng minh": r"\b(?:demonstrat\w*|prove\w*|show\w*|shown)\b",
        "khẳng định": r"\b(?:confirm\w*|establish\w*|affirm\w*)\b",
        "chắc chắn": r"\b(?:certain\w*|definite\w*)\b",
        "gây ra": r"\b(?:caus\w*|lead\w* to|result\w* in|induc\w*)\b",
        "khiến": r"\b(?:caus\w*|lead\w*|make\w*|result\w*)\b",
    },
    "ja": {
        "chứng minh": r"証明|実証|示した|明らかにした",
        "khẳng định": r"確認|確立|わかっている|明らか",
        "gây ra": r"引き起こ|原因",
    },
}
SOURCE_REFS = {
    "en": [(r"\b(?:Figure|Fig\.?)\s*(\d+)", "Hình"), (r"\bTable\s*(\d+)", "Bảng"), (r"\b(?:Equation|Eq\.)\s*\(?(\d+)\)?", "Phương trình"), (r"\bSection\s*(\d+)", "Mục")],
    "ja": [(r"図\s*(\d+)", "Hình"), (r"表\s*(\d+)", "Bảng"), (r"式\s*\(?(\d+)\)?", "Phương trình")],
}
LEFTOVER_EN = r"\b(?:Figure|Fig\.?|Table|Equation|Eq\.)\s*\(?\d"


def count(pattern: str, text: str, flags=re.IGNORECASE) -> int:
    return len(re.findall(pattern, text, flags))


def check_passage(labels: list[str], src: str, dst: str, lang: str) -> list[str]:
    """List of failures (empty means pass)."""
    problems = []
    low = dst.lower()
    if "hedge" in labels:
        need, got = count(SOURCE_HEDGES[lang], src), count(VI_HEDGES, low)
        if got < need:
            problems.append(f"rào đón: nguồn {need}, bản dịch {got}")
        for vi, en in OVERCLAIMS[lang].items():
            claimed = re.search(rf"(?<!không )(?<!chưa )(?<!không thể )(?<!chưa thể ){vi}", low)  # "không thể chứng minh" negates, not a claim
            if claimed and not re.search(en, src, re.IGNORECASE):
                problems.append(f"khẳng định quá mức: '{vi}'")
    if "we-author" in labels:
        if "chúng tôi" not in low:
            problems.append("we-author: thiếu 'chúng tôi'")
        if "chúng ta" in low:
            problems.append("we-author: có 'chúng ta'")
    if "we-reader" in labels and not re.search(r"chúng ta|\bta\b|con người|mọi người", low):  # "Our findings" can still be "của chúng tôi"
        problems.append("we-reader: thiếu 'chúng ta'/'ta'/'con người'")
    if "refs" in labels:
        for pattern, vi in SOURCE_REFS[lang]:
            for num in sorted(set(re.findall(pattern, src))):
                need = len(re.findall(pattern.replace(r"(\d+)", num), src))
                got = len(re.findall(rf"\b{vi}\s*\(?{num}\b", dst))
                if got != need:
                    problems.append(f"tham chiếu: {vi} {num} nguồn {need}, bản dịch {got}")
        if re.search(LEFTOVER_EN, dst):
            problems.append("tham chiếu: còn Figure/Table tiếng Anh")
    return problems


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("outputs", type=Path)
    ap.add_argument("--source-lang", default="en", choices=sorted(LABELS))
    args = ap.parse_args()
    labels = LABELS[args.source_lang]
    passages = {p["id"]: p["text"] for p in json.loads((EVAL / "passages.json").read_text(encoding="utf-8")) if p["id"] in labels or not p["id"].startswith("ja-") or args.source_lang == "ja"}
    data = json.loads(args.outputs.read_text(encoding="utf-8"))
    translations = data["translations"]
    failed, ratios = 0, []
    for pid, src in passages.items():
        dst = translations.get(pid)
        if dst is None:
            continue
        ratios.append(len(dst) / max(1, len(src)))
        if pid not in labels:
            continue
        problems = check_passage(labels[pid], src, dst, args.source_lang)
        failed += bool(problems)
        print(f"{'ĐẠT ' if not problems else 'TRƯỢT'} {pid:16s} [{', '.join(labels[pid])}] {'; '.join(problems)}")
    checked = sum(1 for pid in labels if pid in translations)
    print(f"\n{args.outputs.name}: đạt {checked - failed}/{checked} đoạn có nhãn | độ dài dịch/nguồn trung bình {sum(ratios) / max(1, len(ratios)):.2f} trên {len(ratios)} đoạn"
          + (f" | token vào {data['usage']['prompt_tokens']}" if data.get("usage") else ""))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
