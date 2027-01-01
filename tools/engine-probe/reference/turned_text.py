"""Count the characters that are neither level nor read from bottom to top, in a PDF and in its translation.

turned_text.py SOURCE.pdf TRANSLATED.pdf
"""

import math
import sys
from collections import Counter

import pymupdf


def turned(page: pymupdf.Page) -> Counter:
    """Each visible turned character with its place, direction, size and colour."""
    found = Counter()
    for span in page.get_texttrace():
        degrees = -math.degrees(math.atan2(span["dir"][1], span["dir"][0]))
        if span["type"] == 3 or any(abs(math.remainder(degrees - kept, 360)) <= 0.1 for kept in (0, 90)):
            continue
        for _, _, origin, _ in span["chars"]:
            found[round(origin[0]), round(origin[1]), round(degrees), round(span["size"], 1), tuple(round(c, 2) for c in span["color"])] += 1
    return found


def main() -> None:
    with pymupdf.open(sys.argv[1]) as source, pymupdf.open(sys.argv[2]) as translated:
        pairs = [(turned(a), turned(b)) for a, b in zip(source, translated, strict=True)]
    wanted = [(a, b) for a, b in pairs if a]
    print(f"pages with turned text: {len(wanted)}, of them complete in the translation: {sum(not a - b for a, b in wanted)}")
    print(f"characters: {sum(a.total() for a, _ in wanted)}, found in the same place: {sum((a & b).total() for a, b in wanted)}")
    print(f"turned characters that are only in the translation: {sum((b - a).total() for a, b in pairs)}")


if __name__ == "__main__":
    main()
