"""Prepares a per-page blind evaluation of the image-page redraw route: the old route (Tesseract + BabelDOC) and the new
route (Apple Vision, redrawn).

  uv run --project tools/eval python tools/eval/blind-image-pages.py prepare --runs DIR --out DIR [--seed 7]
  uv run --project tools/eval python tools/eval/blind-image-pages.py score --out DIR

`--runs` holds pairs of `<set>-new` and `<set>-old` directories created by `twinlex translate`. `prepare` builds, for every
page, the original image, image A and image B (in random order) into `--out/blind/`, and writes the key to `--out/key.json` (the
graders must not look at this file).
The graders write `--out/answers.json`: {"<page id>": {"winner": "A"|"B"|"tie", "A": {...scores}, "B": {...}, "note": "..."}}.
`score` joins it with the key and prints a win/loss table per sample set.
"""
import argparse
import json
import random
from collections import defaultdict
from pathlib import Path


def render(pdf: Path, index: int, dpi: int, dest: Path) -> None:
    import pymupdf

    with pymupdf.open(str(pdf)) as doc:
        doc[index].get_pixmap(dpi=dpi).save(str(dest))


def prepare(args) -> None:
    import pymupdf

    runs, out = args.runs, args.out
    (out / "blind").mkdir(parents=True, exist_ok=True)
    (out / "source").mkdir(parents=True, exist_ok=True)
    rng = random.Random(args.seed)
    key: dict[str, dict] = {}
    for new_dir in sorted(runs.glob("*-new")):
        name = new_dir.name[:-4]
        old_dir = runs / f"{name}-old"
        new_mono, old_mono = next(new_dir.glob("*.vi.mono.pdf")), next(old_dir.glob("*.vi.mono.pdf"))
        source = json.loads((new_dir / "result.json").read_text(encoding="utf-8"))["input"]
        for index in range(len(pymupdf.open(source))):
            page_id = f"{name}-p{index + 1}"
            swap = rng.random() < 0.5
            a, b = (old_mono, new_mono) if swap else (new_mono, old_mono)
            render(a, index, args.dpi, out / "blind" / f"{page_id}-A.png")
            render(b, index, args.dpi, out / "blind" / f"{page_id}-B.png")
            render(Path(source), index, args.dpi, out / "source" / f"{page_id}.png")
            key[page_id] = {"set": name, "A": "old" if swap else "new", "B": "new" if swap else "old"}
    (out / "key.json").write_text(json.dumps(key, indent=1), encoding="utf-8")
    print(f"{len(key)} trang ghi vào {out / 'blind'}; khóa: {out / 'key.json'}")


def score(args) -> None:
    key = json.loads((args.out / "key.json").read_text(encoding="utf-8"))
    answers = json.loads((args.out / "answers.json").read_text(encoding="utf-8"))
    table: dict[str, dict[str, int]] = defaultdict(lambda: {"new": 0, "old": 0, "tie": 0})
    detail = []
    for page_id, k in key.items():
        winner = answers[page_id]["winner"]
        side = "tie" if winner == "tie" else k[winner]
        table[k["set"]][side] += 1
        detail.append((page_id, side))
    for name, t in table.items():
        print(f"{name:10s} mới thắng {t['new']}, cũ thắng {t['old']}, hòa {t['tie']}")
    print("theo trang:", ", ".join(f"{p}={s}" for p, s in detail))


def main() -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("prepare")
    p.add_argument("--runs", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--seed", type=int, default=7)
    p.add_argument("--dpi", type=int, default=100)
    p.set_defaults(func=prepare)
    s = sub.add_parser("score")
    s.add_argument("--out", type=Path, required=True)
    s.set_defaults(func=score)
    args = ap.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
