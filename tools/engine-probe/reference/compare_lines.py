"""Compares the text lines read by RapidOCR and by the probe: compare_lines.py PYTHON/lines.json RUST.json"""

import difflib
import json
import sys

python, rust = (json.load(open(path)) for path in sys.argv[1:3])


def edges(points):
    if isinstance(points[0], list):
        xs, ys = zip(*points)
        return [min(xs), min(ys), max(xs), max(ys)]
    return points


def overlap(a, b):
    w, h = min(a[2], b[2]) - max(a[0], b[0]), min(a[3], b[3]) - max(a[1], b[1])
    both = max(0, w) * max(0, h)
    return both / ((a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - both)


def words(text, boxes):
    """The probe has a box for every character: a word goes from the left of its first one to the right of its last one."""
    out, at = [], 0
    for word in text.split():
        start = text.index(word, at)
        at = start + len(word)
        if at <= len(boxes):
            out.append((word, edges(boxes[start])[0], edges(boxes[at - 1])[2]))
    return out


for name, page in python.items():
    if name not in rust:
        continue
    a = [(line["text"], edges(line["box"]), line["words"]) for line in page["lines"]]
    b = [(line["text"] or "", edges(line["box"]), line["words"]) for line in rust[name]["lines"] if line["text"]]
    pairs, left = [], list(b)
    for line in a:
        best = max(left, key=lambda o: overlap(o[1], line[1]), default=None)
        if best and overlap(best[1], line[1]) > 0.3:
            left.remove(best)
            pairs.append((line, best))
    same = sum(x[0] == y[0] for x, y in pairs)
    chars = sum(len(x[0]) for x in a)
    matched = sum(m.size for x, y in pairs for m in difflib.SequenceMatcher(None, x[0], y[0], autojunk=False).get_matching_blocks())
    gaps = sorted(max(abs(p - q) for p, q in zip(x[1], y[1])) for x, y in pairs)
    print(
        f"{name}: {len(a)} / {len(b)} lines, {len(pairs)} paired, {same} with the same text, {matched} of {chars} characters;"
        f" edges differ by {gaps[len(gaps) // 2]:.1f} px (median), {gaps[-1]:.1f} px (most)"
    )
    sides = []
    for x, y in pairs:
        known = [(w, *edges(box)[::2]) for w, box in x[2]]
        height = x[1][3] - x[1][1]
        ours = words(y[0], y[2])
        if [w[0] for w in known] == [w[0] for w in ours]:
            sides += [max(abs(p[1] - q[1]), abs(p[2] - q[2])) / height for p, q in zip(known, ours)]
    if sides:
        sides.sort()
        print(f"    {len(sides)} words: sides differ by {sides[len(sides) // 2]:.2f} of the line height (median), {sides[int(len(sides) * 0.95)]:.2f} (95%)")
    for x, y in pairs:
        if x[0] != y[0]:
            print(f"    {x[0]!r}\n    {y[0]!r}")
    for alone, side in [(line, "Python") for line in a if all(line is not x for x, _ in pairs)] + [(line, "Rust") for line in left]:
        print(f"    only {side}: {alone[0]!r}")
