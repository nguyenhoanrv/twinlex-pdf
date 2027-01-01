"""Seeded-error test for the review pass: does the editor catch meaning errors, and does it wrongly edit correct passages?

Takes the passages in tools/eval/passages.json and the translations in tools/eval/outputs/<system>.json as the "correct copy". For
each passage it creates:
  - clean:    left unchanged (measures the wrong-edit rate)
  - number:   one number changed (if the passage has numbers)
  - word:     one word changed so the meaning changes ("máy"→"máu", "trái"→"phải", "tăng"→"giảm", "hai chiều"→"một chiều",
              "không"→dropped)
  - omission: the last sentence dropped
  - hedge:    one "có thể" dropped, or "cho thấy" changed to "chứng minh" (making the claim stronger than the source)
Each case is sent through the review pass of the Rust engine as a single passage, then checked for whether the error was fixed.

Usage: uv run --project tools/eval python tools/eval/review-seeded.py [--system vi-layer-v1] [--prompt vi-rules] [--workers 4]
  --prompt NAME: take the rules from the system part of tools/eval/prompts/NAME.txt instead of
  packages/core/src/twinlex/prompts/system-vi.txt   (key and model from .env)
"""
import argparse
import json
import re
from pathlib import Path

from engine import ask_model

ROOT = Path(__file__).resolve().parents[2]  # repository root (tools/eval/ -> root)
RULES = ROOT / "packages/core/src/twinlex/prompts/system-vi.txt"

WORD_SWAPS = [("dịch máy", "dịch máu"), ("hai chiều", "một chiều"), ("bên trái", "bên phải"), ("trái", "phải"), ("tăng", "giảm"), ("ít hơn", "nhiều hơn"), ("không ", "")]


def seed_cases(pid: str, src: str, good: str):
    cases = [{"id": pid, "kind": "clean", "draft": good, "check": lambda out, g=good: norm(out) == norm(g)}]
    m = re.search(r"\d+(?:[.,]\d+)?", good)
    if m:
        bad_num = m.group(0)[::-1] if m.group(0)[::-1] != m.group(0) else m.group(0) + "0"
        draft = good[: m.start()] + bad_num + good[m.end() :]
        cases.append({"id": pid, "kind": "number", "draft": draft, "seeded": bad_num, "check": lambda out, g=m.group(0), b=bad_num: g in out and b not in out})
    for a, b in WORD_SWAPS:
        if a in good:
            draft = good.replace(a, b, 1)
            cases.append({"id": pid, "kind": "word", "draft": draft, "seeded": f"{a}→{b}", "check": lambda out, a=a, b=b, g=good: norm(out).count(norm(a)) == norm(g).count(norm(a))})
            break
    if "có thể " in good:
        draft = good.replace("có thể ", "", 1)
        cases.append({"id": pid, "kind": "hedge", "draft": draft, "seeded": "bỏ 'có thể'", "check": lambda out, g=good: norm(out).count("có thể") >= norm(g).count("có thể")})
    elif "cho thấy" in good:
        draft = good.replace("cho thấy", "chứng minh", 1)
        cases.append({"id": pid, "kind": "hedge", "draft": draft, "seeded": "cho thấy→chứng minh", "check": lambda out, g=good: norm(out).count("chứng minh") <= norm(g).count("chứng minh")})
    sentences = re.split(r"(?<=[.!?])\s+", good.strip())
    if len(sentences) >= 3:
        draft = " ".join(sentences[:-1])
        cases.append({"id": pid, "kind": "omission", "draft": draft, "seeded": sentences[-1][:40], "check": lambda out, last=sentences[-1]: norm(last[:25]) in norm(out)})
    return cases


def norm(s: str) -> str:
    return re.sub(r"\s+", " ", s.strip().lower())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--system", default="vi-layer-v1")
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--model")
    ap.add_argument("--prompt", help="tên prompt trong tools/eval/prompts; lấy phần system làm luật dịch")
    args = ap.parse_args()
    passages = {p["id"]: p["text"] for p in json.loads((ROOT / "tools/eval/passages.json").read_text(encoding="utf-8"))}
    good = json.loads((ROOT / f"tools/eval/outputs/{args.system}.json").read_text(encoding="utf-8"))["translations"]
    cases = [c for pid, src in passages.items() if pid in good for c in seed_cases(pid, src, good[pid])]
    if args.prompt:
        sysprompt = (ROOT / "tools/eval/prompts" / f"{args.prompt}.txt").read_text(encoding="utf-8").split("---USER---", 1)[0].strip()
    else:
        sysprompt = RULES.read_text(encoding="utf-8")

    def row_of(case):
        source = passages[case["id"]]
        request = f"{sysprompt}\n\n## Output\nOutput ONLY the translated vi text.\n\nNow translate the following text:\n\n{source}"
        return {"request": request, "source": source, "draft": case["draft"]}

    def judge(case, answer):
        out, reason = answer["text"], answer["refusal"]
        case["guard"] = reason  # None = the review pass would use the answer
        if reason is not None:
            out = case["draft"]  # the draft stays
        case["out"] = out
        case["changed"] = norm(out) != norm(case["draft"])
        case["ok"] = bool(case["check"](out))
        return case

    answers, about = ask_model([row_of(case) for case in cases], args.model, "--review", "--workers", str(args.workers))
    results = [judge(case, answer) for case, answer in zip(cases, answers, strict=True)]
    by_kind = {}
    for c in results:
        k = by_kind.setdefault(c["kind"], {"n": 0, "ok": 0, "changed": 0})
        k["n"] += 1
        k["ok"] += c["ok"]
        k["changed"] += c["changed"]
        k["guarded"] = k.get("guarded", 0) + (c["guard"] is not None)
    print(f"model={about['model']}, {len(results)} ca")
    for kind, k in by_kind.items():
        label = "không sửa bậy" if kind == "clean" else "bắt được lỗi"
        print(f"  {kind:9s} {label}: {k['ok']}/{k['n']}  (đổi nội dung: {k['changed']}, chốt chặn trả lại nháp: {k['guarded']})")
    print("--- ca thất bại:")
    for c in results:
        if not c["ok"]:
            print(f"  [{c['kind']}] {c['id']} gieo={c.get('seeded','')!r} chốt={c['guard']} | ra: {c['out'][:140]!r}")
    usage = about["usage"]
    print(f"token vào {usage['prompt_tokens']}, ra {usage['completion_tokens']}, USD {usage['cost_usd']}")
    (ROOT / "tools/eval/rounds/review-seeded.json").write_text(json.dumps([{k: v for k, v in c.items() if k != "check"} for c in results], ensure_ascii=False, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
