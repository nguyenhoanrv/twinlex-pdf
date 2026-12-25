"""Makes the book of the speed test: a PDF and its "translation", with the files the app keeps next to a translation.

  uv run python apps/desktop/perf/make-book.py

Everything is generated (made-up words, no real document), in perf/public/book. The size is that of a large handbook, where every list, highlight
and edit of the app exists hundreds or thousands of times.
"""

import json
import random
from pathlib import Path

import pymupdf

PAGES = 500
PARAGRAPHS = 12  # a page
HIGHLIGHTS = 900
EDITS = 5000
WIDTH, HEIGHT = 612, 792
LEFT, TOP, LINE, SIZE = 72, 60, 11.5, 9.5

EN = [
    "system",
    "user",
    "process",
    "value",
    "change",
    "need",
    "context",
    "design",
    "review",
    "model",
    "scope",
    "risk",
    "plan",
    "team",
    "data",
    "result",
    "method",
    "goal",
    "task",
    "state",
]
VI = [
    "hệ",
    "thống",
    "người",
    "dùng",
    "quy",
    "trình",
    "giá",
    "trị",
    "thay",
    "đổi",
    "nhu",
    "cầu",
    "bối",
    "cảnh",
    "thiết",
    "kế",
    "rà",
    "soát",
    "mô",
    "hình",
    "phạm",
    "vi",
    "rủi",
    "ro",
    "kế",
    "hoạch",
]


def paragraph(rng: random.Random, words: list[str]) -> list[str]:
    return [
        " ".join(rng.choice(words) for _ in range(13)).capitalize() for _ in range(4)
    ]


def main() -> None:
    rng = random.Random(1)
    out = Path(__file__).parent / "public" / "book"
    out.mkdir(parents=True, exist_ok=True)
    font = str(
        Path(__file__).parents[3]
        / "packages/core/src/twinlex/data/fonts/NotoSerif-Regular.ttf"
    )
    source, translation = pymupdf.open(), pymupdf.open()
    records, toc = [], []
    for n in range(1, PAGES + 1):
        pages = [
            doc.new_page(width=WIDTH, height=HEIGHT) for doc in (source, translation)
        ]
        for page in pages:
            page.insert_font(fontname="noto", fontfile=font)
        if n % 20 == 1:
            toc.append([1, f"Chapter {n // 20 + 1}", n])
        lines: list[list[str]] = [[], []]
        for i in range(PARAGRAPHS):
            top = TOP + i * 5 * LINE
            texts = [paragraph(rng, EN), paragraph(rng, VI)]
            for page_lines, text in zip(lines, texts):
                page_lines += [*text, ""]
            box = [LEFT / WIDTH, top / HEIGHT, 540 / WIDTH, (top + 4.3 * LINE) / HEIGHT]
            src, dst = (" ".join(text) for text in texts)
            records.append(
                {
                    "id": f"p{n}-{i:02}",
                    "page": n,
                    "kind": "body",
                    "src_box": box,
                    "dst_boxes": [box],
                    "src_text": src,
                    "dst_text": dst,
                    "source_key": f"{n:08x}{i:08x}",
                    "src_raw": src,
                    "dst_raw": dst,
                }
            )
        for page, page_lines in zip(pages, lines):
            page.insert_text(
                (LEFT, TOP + LINE),
                page_lines,
                fontname="noto",
                fontsize=SIZE,
                lineheight=LINE / SIZE,
            )
    for doc, name in ((source, "book.pdf"), (translation, "book.vi.mono.pdf")):
        doc.set_toc(toc)
        doc.subset_fonts()
        doc.save(str(out / name), garbage=3, deflate=True)
    colors = ["yellow", "blue", "red", "green"]
    highlights = [
        {
            "id": f"h{i}",
            "paragraph_id": r["id"],
            "side": "dst",
            "page": r["page"],
            "color": colors[i % 4],
            "rects": [[r["src_box"][0], r["src_box"][1], 0.6, r["src_box"][1] + 0.015]],
            "text": r["dst_text"][:80],
            "offset": 0,
            "created_at": "2026-01-01T00:00:00Z",
            **({"note": "Ghi chú **mẫu** cho đoạn này."} if i % 3 == 0 else {}),
        }
        for i, r in enumerate(
            sorted(rng.sample(records, HIGHLIGHTS), key=lambda r: r["id"])
        )
    ]
    edits = {
        r["id"]: {
            "source_key": r["source_key"],
            "src_text": r["src_text"],
            "translation": r["dst_raw"],
        }
        for r in rng.sample(records, EDITS)
    }
    files = {
        "paragraphs": {
            "version": 1,
            "source_pdf": "book.pdf",
            "run_started_at": "2026-01-01T00:00:00+07:00",
            "paragraphs": records,
        },
        "notes": {"version": 2, "highlights": highlights},
        "overrides": {"version": 1, "items": edits},
        "baseline": {
            "applied": [],
            "memory": {r["source_key"]: r["dst_raw"] for r in records},
        },
    }
    for name, data in files.items():
        (out / f"{name}.json").write_text(
            json.dumps(data, ensure_ascii=False), encoding="utf-8"
        )
    print(
        f"{PAGES} trang, {len(records)} đoạn, {HIGHLIGHTS} highlight, {EDITS} chỗ sửa -> {out}"
    )


if __name__ == "__main__":
    main()
