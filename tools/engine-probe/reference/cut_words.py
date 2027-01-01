"""Words cut in two at the end of a line: cut_words.py TYPESETTING.json[.zst]...

Reads the document after typesetting. A line may end inside the text only at a space, next to a formula, or next to a character that is no
letter or digit. Spaces at the end of a line are not in the document, so the text that was typeset decides.
"""

import io
import json
import re
import sys
from pathlib import Path

import zstandard

FORMULA = "\ufffc"


def load(path):
    data = path.read_bytes()
    if path.suffix == ".zst":
        data = zstandard.ZstdDecompressor().stream_reader(io.BytesIO(data)).read()
    return json.loads(data)


def drawn(paragraph):
    """(character, x, y) of every drawn character that is not a space."""
    for item in paragraph["content"]:
        value = item.get("RenderedCharacter", {}).get("value")
        if value is None:
            yield FORMULA, None, None
            continue
        text = value["payload"].get("RenderedGlyph", {}).get("char_unicode", FORMULA)
        if text and not text.isspace():
            yield text, value["bounding_box"]["x"], value["bounding_box"]["y"]


def cuts(paragraph):
    text = re.sub(r"</?style[^>]*>", "", paragraph.get("unicode") or "")
    text = re.sub(r"\{v\d+\}", FORMULA, text)
    letters = [(m.group(), m.start()) for m in re.finditer(r"\S", text)]
    at, last = 0, None
    for character, x, y in drawn(paragraph):
        if x is None or character == FORMULA:
            last = None
            continue
        while at < len(letters) and letters[at][0] != character:
            at += 1
        if at == len(letters):
            return
        place = letters[at][1]
        at += 1
        if last and last[2] - y > 2 and x < last[1] and place == last[3] + 1 and character.isalnum() and last[0].isalnum():
            start = max(text.rfind(" ", 0, place), 0)
            yield text[start:place].strip() + "|" + text[place:].split(" ")[0]
        last = (character, x, y, place)


for name in sys.argv[1:]:
    document = load(Path(name))
    found = [(page["page_number"], cut) for page in document["pages"] for p in page["paragraphs"] for cut in cuts(p)]
    lines = sum(1 for page in document["pages"] for _ in page["paragraphs"])
    print(f"{name}: {len(found)} words cut in {lines} paragraphs, {len(document['pages'])} pages")
    for number, cut in found[:40]:
        print(f"    page {number}: {cut}")
