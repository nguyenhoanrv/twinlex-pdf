"""Blind evaluation of English→Vietnamese translations.

Commands:
  build                         extract the sample passages from the source PDFs into tools/eval/passages.json
  translate --system NAME       translate every passage with the prompt tools/eval/prompts/NAME.txt, write tools/eval/outputs/NAME.json
  render --round N --systems a,b   create tools/eval/rounds/round-N.html (A/B randomly shuffled) and round-N.key.json
  score --round N               read tools/eval/rounds/round-N.answers.json and compute the win rates

Prompt file: the system part, then a ---USER--- line, then the user message template with {text}. Without ---USER--- the user
message is {text}.
`translate` asks the model of .env in the current folder, through the Rust engine.

Usage: uv run --project tools/eval python tools/eval/blind-eval.py <command> ...
"""
import argparse
import html
import json
import random
import re
import sys
from pathlib import Path

from engine import ask_model

ROOT = Path(__file__).resolve().parents[2]  # repository root (tools/eval/ -> root)
EVAL = ROOT / "tools" / "eval"

# Sample passages: (id, field, pdf, 1-based page, opening phrase, closing phrase)
PASSAGES = [
    ("att-abstract", "AI", "samples/attention/attention-is-all-you-need.pdf", 1, "The dominant sequence transduction models", "large and limited training data."),
    ("att-intro", "AI", "samples/attention/attention-is-all-you-need.pdf", 2, "Recurrent neural networks, long short-term memory", "constraint of sequential computation, however, remains."),
    ("att-selfattn", "AI", "samples/attention/attention-is-all-you-need.pdf", 2, "Self-attention, sometimes called intra-attention", "[4, 27, 28, 22]."),
    ("att-encoder", "AI", "samples/attention/attention-is-all-you-need.pdf", 3, "The encoder is composed of a stack of", "= 512."),
    ("att-multihead", "AI", "samples/attention/attention-is-all-you-need.pdf", 5, "Multi-head attention allows the model to jointly attend", "averaging inhibits this."),
    ("bert-abstract", "AI", "samples/bert/bert.pdf", 1, "We introduce a new language representation model called BERT", "such as question answering and language inference"),
    ("bert-strategies", "AI", "samples/bert/bert.pdf", 1, "There are two existing strategies for applying", "general language representations."),
    ("bert-argue", "AI", "samples/bert/bert.pdf", 1, "We argue that current techniques restrict", "context from both directions."),
    ("bert-arch", "AI", "samples/bert/bert.pdf", 3, "BERT’s model architecture is a multi-layer", "The Annotated Transformer."),
    ("bert-sizes", "AI", "samples/bert/bert.pdf", 3, "In this work, we denote the number of layers", "Total Parameters=340M)."),
    # Passages with hedged sentences, both senses of "we" and Figure/Table references; their check labels live in tools/eval/style-check.py
    ("att-observe", "AI", "samples/attention/attention-is-all-you-need.pdf", 9, "In Table 3 rows (B), we observe", "may be beneficial."),
    ("st-abs-concl", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 2, "Screen-time differs across age and race", "may negatively impact sleep."),
    ("st-intro-light", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 2, "Light in the blue spectrum", "counter-productive to sleep preparation."),
    ("st-aims", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 2, "We sought to leverage data", "associated with decreased sleep quality."),
    ("st-assoc-fig", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 6, "In pursuing the hypothesis-free approach", "longer average screentimes (Fig 3)."),
    ("st-sleep-fig", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 9, "After adjustment for age, sex, race/ethnicity, and history of sleep apnea", "with longer average screen-time (Fig 4)."),
    ("st-disc-income", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 10, "Of interest, neither income nor education", "(i.e., running apps)."),
    ("st-disc-trial", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 10, "Exposure to blue light from such backlit", "may not extrapolate to smartphone use."),
    ("st-limits-cause", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 11, "Finally, in regards to the analyses related to screen-time and sleep", "could lead to more screen-time."),
    ("st-findings", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 11, "Our findingssuggest that smartphone", "between smartphone use and sleep is necessary."),
    # Japanese source (jxiv, CC BY 4.0): translated and scored with --only ja- and the Japanese prompt
    ("ja-936-labor", "JA", "samples/ja/jxiv-936.pdf", 1, "生成 AI は産業革命時の内燃機関と", "補う可能性がある。"),
    ("ja-936-quality", "JA", "samples/ja/jxiv-936.pdf", 4, "ここから英語の画像品質と指示追", "提案手法の有用性があると考えられる。"),
    ("ja-936-fig", "JA", "samples/ja/jxiv-936.pdf", 4, "しかし、提案手法は定量的な面では", "シマウマの顔が不自然である。"),
    ("ja-936-mia", "JA", "samples/ja/jxiv-936.pdf", 4, "図 2 の画像間に法的な意味での類似性は見られず", "と思われる。"),
    ("ja-1746-pattern", "JA", "samples/ja/jxiv-1746.pdf", 8, "これらは、LLM が十分な情報識別能力を持たず", "可能性を示唆している。"),
    ("ja-1746-table", "JA", "samples/ja/jxiv-1746.pdf", 12, "結果を表 1 に示すと", "確認できる。"),
    ("ja-1746-role", "JA", "samples/ja/jxiv-1746.pdf", 13, "つまり、より過激な表現により", "可能性が示唆される。"),
    ("ja-1746-halluc", "JA", "samples/ja/jxiv-1746.pdf", 14, "それら自体が hallucination の発生に直結する構造的問題であり", "発生する可能性がある。"),
    ("st-concl-we", "Y sinh", "samples/screen-time/screen-time-sleep.pdf", 12, "Our findings demonstrate that we spend", "associated with a lower quality of sleep."),
]


def page_text(pdf: Path, page: int) -> str:
    import pypdfium2 as pdfium

    doc = pdfium.PdfDocument(str(pdf))
    raw = doc[page - 1].get_textpage().get_text_range()
    raw = raw.replace("\r\n", "\n")
    raw = re.sub(r"-\n(?=[a-z])", "", raw)  # join words hyphenated at line ends
    raw = raw.replace("￾", "").replace("­", "")  # some PDFs (BERT) encode the end-of-line hyphen as U+FFFE
    raw = raw.replace("\n", " ")
    return re.sub(r"\s+", " ", raw)


def cmd_build(_args):
    items = []
    for pid, domain, pdf, page, start, end in PASSAGES:
        text = page_text(ROOT / pdf, page)
        i = text.find(start)
        j = text.find(end, i) if i >= 0 else -1
        if i < 0 or j < 0:
            print(f"KHÔNG TÌM THẤY {pid}: start={i} end={j}", file=sys.stderr)
            continue
        passage = text[i : j + len(end)]
        items.append({"id": pid, "domain": domain, "source": f"{pdf} p.{page}", "text": passage, "words": len(passage.split())})
    EVAL.mkdir(exist_ok=True)
    (EVAL / "passages.json").write_text(json.dumps(items, ensure_ascii=False, indent=2), encoding="utf-8")
    for it in items:
        print(f"{it['id']:16s} {it['words']:4d} từ  {it['text'][:70]}...")
    print(f"ghi {len(items)} đoạn vào tools/eval/passages.json")


def load_prompt(name: str):
    raw = (EVAL / "prompts" / f"{name}.txt").read_text(encoding="utf-8")
    if "---USER---" in raw:
        system, user = raw.split("---USER---", 1)
        return system.strip(), user.strip()
    return raw.strip(), "{text}"


def cmd_translate(args):
    system, user_tpl = load_prompt(args.system)
    passages = [p for p in json.loads((EVAL / "passages.json").read_text(encoding="utf-8")) if p["id"].startswith(args.only)]
    rows = [
        {
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": user_tpl.replace("{text}", it["text"])}],
            "temperature": args.temperature,
        }
        for it in passages
    ]
    answers, about = ask_model(rows, args.model)
    out = {it["id"]: answer["text"] for it, answer in zip(passages, answers, strict=True)}
    for pid, text in out.items():
        print(f"{pid:16s} {len(text.split()):4d} từ  {text[:70]}...")
    model = about["model"]
    usage = {k: about["usage"][k] for k in ("prompt_tokens", "completion_tokens", "cost_usd")}
    (EVAL / "outputs").mkdir(exist_ok=True)
    (EVAL / "outputs" / f"{args.system}.json").write_text(
        json.dumps({"system": args.system, "model": model, "usage": usage, "translations": out}, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print(f"ghi tools/eval/outputs/{args.system}.json | model={model} | tokens vào={usage["prompt_tokens"]} ra={usage["completion_tokens"]} USD={usage["cost_usd"]}")


def normalized_with_map(raw: str):
    """Normalizes like page_text but keeps a mapping from normalized characters back to raw character indices."""
    out, idx = [], []
    i, n = 0, len(raw)
    while i < n:
        ch = raw[i]
        if ch in ("￾", "­"):
            i += 1
            continue
        if ch == "-" and raw[i + 1 : i + 3] == "\r\n" and i + 3 < n and raw[i + 3].islower():
            i += 3  # end-of-line hyphen: drop both the hyphen and the newline
            continue
        if ch in "\r\n\t ":
            if out and out[-1] != " ":
                out.append(" ")
                idx.append(i)
            i += 1
            continue
        out.append(ch)
        idx.append(i)
        i += 1
    return "".join(out).strip(), idx


def passage_rect(textpage, passage: str):
    raw = textpage.get_text_range()
    normalized, idx = normalized_with_map(raw)
    start = normalized.find(passage[:60])
    if start < 0:
        return None
    end = normalized.find(passage[-40:], start)
    end = end + len(passage[-40:]) if end >= 0 else min(start + len(passage), len(normalized))
    raw_indices = idx[start:end]
    boxes = [textpage.get_charbox(i) for i in raw_indices if 0 <= i < textpage.count_chars()]
    boxes = [b for b in boxes if b[2] > b[0] and b[3] > b[1]]
    if not boxes:
        return None
    return (min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), max(b[3] for b in boxes))


def cmd_import_pdf(args):
    """Loads the translation of each passage by extracting the text inside the same box on the translated page."""
    import pypdfium2 as pdfium

    mapping = dict(m.split("=", 1) for m in args.map)
    passages = json.loads((EVAL / "passages.json").read_text(encoding="utf-8"))
    out = {}
    for it in passages:
        src_pdf, page_no = it["source"].rsplit(" p.", 1)
        trans_pdf = mapping.get(src_pdf)
        if not trans_pdf:
            print(f"{it['id']:16s} bỏ qua: không có bản dịch cho {src_pdf}")
            continue
        page_index = int(page_no) - 1
        src_page = pdfium.PdfDocument(str(ROOT / src_pdf))[page_index].get_textpage()
        rect = passage_rect(src_page, it["text"])
        if not rect:
            print(f"{it['id']:16s} không tìm thấy đoạn trong trang nguồn")
            continue
        l, b, r, t = rect
        inset = 1.5
        trans_page = pdfium.PdfDocument(str(ROOT / trans_pdf))[page_index].get_textpage()
        text = trans_page.get_text_bounded(left=l + inset, bottom=b + inset, right=r - inset, top=t - inset)
        text = re.sub(r"\s+", " ", text.replace("\r\n", " ")).strip()
        out[it["id"]] = text
        print(f"{it['id']:16s} {len(text):5d} ký tự  {text[:70]}...")
    (EVAL / "outputs").mkdir(exist_ok=True)
    (EVAL / "outputs" / f"{args.system}.json").write_text(
        json.dumps({"system": args.system, "source": "pdf", "map": mapping, "translations": out}, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print(f"ghi tools/eval/outputs/{args.system}.json ({len(out)} đoạn)")


def load_output(name: str) -> dict:
    data = json.loads((EVAL / "outputs" / f"{name}.json").read_text(encoding="utf-8"))
    return data["translations"] if "translations" in data else data


def cmd_render(args):
    systems = args.systems.split(",")
    if len(systems) != 2:
        sys.exit("render cần đúng 2 hệ thống, ví dụ --systems baseline,vi-layer-v1")
    passages = [p for p in json.loads((EVAL / "passages.json").read_text(encoding="utf-8")) if p["id"].startswith(args.only)]
    outputs = {s: load_output(s) for s in systems}
    rng = random.Random(args.seed)
    key, cards = {}, []
    for it in passages:
        order = systems[:] if rng.random() < 0.5 else systems[::-1]
        key[it["id"]] = {"A": order[0], "B": order[1]}
        cards.append(
            f"""
<section class="item" data-id="{it['id']}">
  <h2>{html.escape(it['id'])} <small>{html.escape(it['domain'])} · {html.escape(it['source'])}</small></h2>
  <div class="src">{html.escape(it['text'])}</div>
  <div class="pair">
    <div class="box"><h3>A</h3><p>{html.escape(outputs[order[0]].get(it['id'], '(trống)'))}</p></div>
    <div class="box"><h3>B</h3><p>{html.escape(outputs[order[1]].get(it['id'], '(trống)'))}</p></div>
  </div>
  <div class="vote">
    <label><input type="radio" name="{it['id']}" value="A"> A tốt hơn</label>
    <label><input type="radio" name="{it['id']}" value="B"> B tốt hơn</label>
    <label><input type="radio" name="{it['id']}" value="tie"> Ngang nhau</label>
    <input class="note" name="note-{it['id']}" placeholder="ghi chú ngắn (tùy chọn)">
  </div>
</section>"""
        )
    page = f"""<!doctype html>
<html lang="vi"><head><meta charset="utf-8"><title>Chấm mù vòng {args.round}</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
:root {{ --bg:#fff; --fg:#1a1a1a; --muted:#666; --box:#f5f5f3; --line:#ddd; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg:#141414; --fg:#eee; --muted:#aaa; --box:#1f1f1f; --line:#333; }} }}
body {{ background:var(--bg); color:var(--fg); font:16px/1.5 system-ui, sans-serif; margin:0; padding:16px; max-width:1100px; margin-inline:auto; }}
h1 {{ font-size:1.3rem }} h2 {{ font-size:1rem; margin:0 0 6px }} h2 small {{ color:var(--muted); font-weight:normal }}
.item {{ border-top:1px solid var(--line); padding:18px 0 }}
.src {{ color:var(--muted); font-size:.95rem; margin-bottom:10px }}
.pair {{ display:grid; grid-template-columns:1fr 1fr; gap:12px }} @media (max-width:700px) {{ .pair {{ grid-template-columns:1fr }} }}
.box {{ background:var(--box); padding:10px 12px; border-radius:6px }} .box h3 {{ margin:0 0 4px; font-size:.9rem }}
.vote {{ margin-top:8px; display:flex; gap:14px; flex-wrap:wrap; align-items:center }}
.note {{ flex:1; min-width:180px; padding:4px 6px; background:var(--bg); color:var(--fg); border:1px solid var(--line); border-radius:4px }}
textarea {{ width:100%; height:120px; margin-top:8px; background:var(--box); color:var(--fg); border:1px solid var(--line) }}
button {{ padding:8px 14px; font-size:1rem }}
</style></head><body>
<h1>Chấm mù vòng {args.round}: bên nào tiếng Việt tốt hơn?</h1>
<p>Đọc đoạn gốc rồi chọn A hoặc B. Bạn không biết bên nào là hệ thống nào; chìa khóa nằm trong round-{args.round}.key.json. Xong bấm Xuất kết quả, lưu nội dung vào <code>tools/eval/rounds/round-{args.round}.answers.json</code>.</p>
{''.join(cards)}
<p><button onclick="exportAnswers()">Xuất kết quả</button> <button onclick="downloadAnswers()">Tải file answers.json</button></p>
<textarea id="out" readonly></textarea>
<script>
function collect() {{
  const r = {{}};
  document.querySelectorAll('.item').forEach(s => {{
    const id = s.dataset.id;
    const v = s.querySelector('input[type=radio]:checked');
    const n = s.querySelector('.note').value.trim();
    r[id] = {{ vote: v ? v.value : null, note: n }};
  }});
  return JSON.stringify(r, null, 2);
}}
function exportAnswers() {{ document.getElementById('out').value = collect(); }}
function downloadAnswers() {{
  const blob = new Blob([collect()], {{type: 'application/json'}});
  const a = document.createElement('a'); a.href = URL.createObjectURL(blob); a.download = 'round-{args.round}.answers.json'; a.click();
}}
</script></body></html>"""
    (EVAL / "rounds").mkdir(exist_ok=True)
    (EVAL / "rounds" / f"round-{args.round}.html").write_text(page, encoding="utf-8")
    (EVAL / "rounds" / f"round-{args.round}.key.json").write_text(json.dumps(key, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"ghi tools/eval/rounds/round-{args.round}.html và round-{args.round}.key.json ({len(passages)} mục, hệ thống: {systems})")


def cmd_score(args):
    key = json.loads((EVAL / "rounds" / f"round-{args.round}.key.json").read_text(encoding="utf-8"))
    answers = json.loads((EVAL / "rounds" / f"round-{args.round}.answers.json").read_text(encoding="utf-8"))
    wins, ties, skipped = {}, 0, 0
    for pid, k in key.items():
        vote = (answers.get(pid) or {}).get("vote")
        if vote in ("A", "B"):
            wins[k[vote]] = wins.get(k[vote], 0) + 1
        elif vote == "tie":
            ties += 1
        else:
            skipped += 1
    total = len(key)
    for system, n in sorted(wins.items(), key=lambda x: -x[1]):
        print(f"{system:20s} thắng {n}/{total}")
    print(f"ngang nhau {ties}, bỏ trống {skipped}")
    for pid, a in answers.items():
        if a.get("note"):
            print(f"  {pid}: {a['vote']} ({key[pid].get(a['vote'], '?')}) — {a['note']}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("build").set_defaults(fn=cmd_build)
    t = sub.add_parser("translate")
    t.add_argument("--system", required=True)
    t.add_argument("--model")
    t.add_argument("--temperature", type=float, default=0.0)
    t.add_argument("--only", default="", help="chỉ các đoạn có id bắt đầu bằng chuỗi này (ví dụ ja-)")
    t.set_defaults(fn=cmd_translate)
    ip = sub.add_parser("import-pdf", help="nạp bản dịch từ PDF đã dịch: --map <pdf nguồn>=<pdf dịch> (lặp lại được)")
    ip.add_argument("--system", required=True)
    ip.add_argument("--map", action="append", required=True)
    ip.set_defaults(fn=cmd_import_pdf)
    r = sub.add_parser("render")
    r.add_argument("--round", type=int, required=True)
    r.add_argument("--systems", required=True)
    r.add_argument("--seed", type=int, default=None)
    r.add_argument("--only", default="", help="chỉ các đoạn có id bắt đầu bằng chuỗi này (ví dụ ja-)")
    r.set_defaults(fn=cmd_render)
    s = sub.add_parser("score")
    s.add_argument("--round", type=int, required=True)
    s.set_defaults(fn=cmd_score)
    args = ap.parse_args()
    args.fn(args)


if __name__ == "__main__":
    main()
