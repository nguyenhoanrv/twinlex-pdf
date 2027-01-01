"""Compare the ToUnicode tables of two PDFs: what a reader copies or searches for each glyph.

text_tables.py PYTHON.pdf RUST.pdf
"""

import re
import sys
from collections import Counter

import pymupdf


def tables(path: str) -> Counter:
    """The mappings of every font, by the name of the font without its subset tag."""
    found = Counter()
    with pymupdf.open(path) as doc:
        for xref in range(1, doc.xref_length()):
            kind, value = doc.xref_get_key(xref, "ToUnicode")
            if kind != "xref":
                continue
            name = doc.xref_get_key(xref, "BaseFont")[1].split("+")[-1].lstrip("/")
            table = doc.xref_stream(int(value.split()[0])) or b""
            for block in re.findall(rb"beginbfchar(.+?)endbfchar", table, re.DOTALL):
                found.update((name, *pair) for pair in re.findall(rb"<(\w+)>\s*<(\w+)>", block.lower()))
            for block in re.findall(rb"beginbfrange(.+?)endbfrange", table, re.DOTALL):
                found.update((name, b" ".join(line.lower().split())) for line in block.splitlines() if line.strip())
    return found


def main() -> None:
    python, rust = tables(sys.argv[1]), tables(sys.argv[2])
    print(f"mappings: {python.total()} / {rust.total()}, only Python {(python - rust).total()}, only Rust {(rust - python).total()}")
    for side in (python - rust, rust - python):
        print("   ", list(side)[:4])


if __name__ == "__main__":
    main()
