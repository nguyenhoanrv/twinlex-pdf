"""Numbers of a source paragraph that its translation no longer has.

Compared by value, not by spelling: "4.5 million" is "4,5 triệu", "1,000" is "1.000", "36M" is "36 triệu", "1億2000万" is "120 triệu".
The check runs one way only, from the digits of the source to the translation. A translation may well write digits the source spells out
("five" -> "5", "March" -> "tháng 3"), so an extra number is no sign of an error.
"""

import re
import unicodedata
from decimal import Decimal

TAGS_RE = re.compile(r"\{v?\d+\}|\[\[.*?\]\]|%%.*?%%|<[^>]+>")
TOKEN_RE = re.compile(r"\d+(?:[.,]\d+)*")
# "1 000" with a non-breaking or thin space; an ordinary space is not taken for a thousands separator
GROUP_SPACE_RE = re.compile(r"(?<=\d)[\u00a0\u2009\u202f](?=\d{3}(?!\d))")

EN_SCALE = {"thousand": 3, "million": 6, "billion": 9, "trillion": 12, "bn": 9, "mn": 6}
VI_SCALE = {"nghìn tỷ": 12, "nghìn tỉ": 12, "ngàn tỷ": 12, "ngàn tỉ": 12, "nghìn": 3, "ngàn": 3, "vạn": 4, "triệu": 6, "tỷ": 9, "tỉ": 9}
JA_SCALE = {"千": 3, "万": 4, "億": 8, "兆": 12}
LETTER_SCALE = {"K": 3, "k": 3, "M": 6, "B": 9, "T": 12}  # only glued to the number: "36M", not "3 m"
SCALE_RE = re.compile(
    r"(?:[KkMBT](?![\w-])|\s*(?:" + "|".join(sorted((*EN_SCALE, *VI_SCALE), key=len, reverse=True)) + r")s?(?!\w)|\s*[千万億兆])",
    re.I,
)

# Numbers a Vietnamese sentence may spell out. "năm" also means "year", so it counts only where it cannot be one
VI_WORDS = {
    "không": 0, "một": 1, "hai": 2, "ba": 3, "bốn": 4, "tư": 4, "năm": 5, "sáu": 6, "bảy": 7, "tám": 8, "chín": 9, "mười": 10,
    "mười một": 11, "mười hai": 12, "nhất": 1, "nhì": 2, "đầu tiên": 1, "thập kỷ": 10, "thập niên": 10, "thế kỷ": 100,
}  # fmt: skip
VI_WORD_RE = re.compile(r"(?<!\w)(?:" + "|".join(sorted(VI_WORDS, key=len, reverse=True)) + r")(?!\w)", re.I)
YEAR_WORD_RE = re.compile(
    r"(?:(?:mỗi|hằng|hàng|trong|vào|từ|đến|cuối|giữa|đầu|các|những)\s+năm(?!\w))|năm(?=\s*(?:\d|nay|trước|sau|qua))", re.I
)
MONTHS = ("january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december")
NAMED_RE = re.compile(r"[A-Za-z]-?$")  # "LAION-5B", "GPT-4": a name, which a translation may mention fewer times
DECADE_RE = re.compile(r"\s?(?:s(?!\w)|年代)")  # "1990s", "1990年代" -> "thập niên 90"
TENTHS_RE = re.compile(r"\s*割")
ERAS = {"令和": 2018, "平成": 1988, "昭和": 1925, "大正": 1911, "明治": 1867}


def _values(token: str) -> tuple[Decimal | None, Decimal | None]:
    """(the token read the English way, read the Vietnamese way); None where that way cannot write it."""

    def read(thousands: str, decimal: str) -> Decimal | None:
        t, d = re.escape(thousands), re.escape(decimal)
        m = re.fullmatch(rf"(\d+|\d{{1,3}}(?:{t}\d{{3}})+)(?:{d}(\d+))?", token)
        return Decimal(m.group(1).replace(thousands, "") + ("." + m.group(2) if m.group(2) else "")) if m else None

    return read(",", "."), read(".", ",")


def _scale_of(text: str, end: int) -> tuple[int, int]:
    """(power of ten, end) of the scale word after a number, (0, end) when there is none."""
    m = SCALE_RE.match(text, end)
    if not m:
        return 0, end
    word = m.group(0).strip()
    if m.group(0) in LETTER_SCALE:
        return LETTER_SCALE[m.group(0)], m.end()
    lower = word.lower()
    for table in (VI_SCALE, EN_SCALE, JA_SCALE):
        if lower in table:
            return table[lower], m.end()
        if lower.rstrip("s") in table:
            return table[lower.rstrip("s")], m.end()
    return 0, end


def _numbers(text: str) -> list[tuple[str, int, list[tuple[str, int]]]]:
    """The numbers of a text as (spelling, position, [(digit token, power of ten)]). More than one part is a compound such as 1億2000万 or
    "1 triệu 200 nghìn", whose value is the sum."""
    found: list[tuple[str, int, list[tuple[str, int]]]] = []
    previous_end, previous_power, start = -1, 0, 0
    for m in TOKEN_RE.finditer(text):
        power, end = _scale_of(text, m.end())
        if found and previous_power and power < previous_power and not text[previous_end : m.start()].strip():
            found[-1] = (text[start:end], start, [*found[-1][2], (m.group(0), power)])
        else:
            start = m.start()
            found.append((text[start:end], start, [(m.group(0), power)]))
        previous_end, previous_power = end, power
    return found


def _total(parts: list[tuple[str, int]], way: int) -> Decimal | None:
    total = Decimal(0)
    for token, power in parts:
        value = _values(token)[way]
        if value is None:
            return None
        total += value.scaleb(power)
    return total


def _clean(text: str) -> str:
    # before NFKC, which turns those spaces into ordinary ones
    return TAGS_RE.sub(" ", unicodedata.normalize("NFKC", GROUP_SPACE_RE.sub("", text)))


def _as_written(parts: list[tuple[str, int]], way: int) -> set[Decimal]:
    """The value of the digits without a glued letter: the "m" of "10m" may be metres, which a translation may write "10M"."""
    if len(parts) != 1 or parts[0][1] == 0:
        return set()
    value = _values(parts[0][0])[way]
    return set() if value is None else {value}


def _source_numbers(source: str, source_lang: str) -> list[tuple[str, set[Decimal], bool]]:
    """(spelling, the values that stand for it, whether it belongs to a name) of every number the translation has to keep."""
    text = _clean(source)
    needed: list[tuple[str, set[Decimal], bool]] = []
    for spelled, start, parts in _numbers(text):
        named = NAMED_RE.search(text, max(0, start - 2), start) is not None
        value = _total(parts, 0)
        if value is None:  # "1,2" in a citation or "3.1.4": the parts are numbers of their own
            needed += [(p, {Decimal(p)}, named) for token, _ in parts for p in re.findall(r"\d+", token)]
            continue
        values = {value}
        if spelled[-1:] in LETTER_SCALE:
            values |= _as_written(parts, 0)
        after = start + len(spelled)
        if 1900 <= value < 2100 and DECADE_RE.match(text, after):
            values.add(value % 100)
        if source_lang == "ja":
            if TENTHS_RE.match(text, after):  # tenths: 6割 is 60 %
                values.add(value * 10)
            before = text[max(0, start - 4) : start].rstrip()
            values |= {base + value for era, base in ERAS.items() if before.endswith(era)}
        needed.append((spelled.strip(), values, named))
    return needed


def _take(pool: list[set[Decimal]], values: set[Decimal]) -> bool:
    """Removes the first number of `pool` that can be one of `values`."""
    at = next((i for i, have in enumerate(pool) if have & values), None)
    if at is None:
        return False
    del pool[at]
    return True


def _translated_values(output: str) -> tuple[list[set[Decimal]], list[set[Decimal]], list[Decimal]]:
    """(one set of possible values per number written in the translation, the same for numbers inside names, the parts of the tokens that
    may be lists or versions)."""
    text = _clean(output)
    wholes: list[set[Decimal]] = []
    names: list[set[Decimal]] = []
    parts_of_lists: list[Decimal] = []
    for spelled, start, parts in _numbers(text):
        values = {v for v in (_total(parts, 0), _total(parts, 1)) if v is not None}
        if spelled[-1:] in LETTER_SCALE:
            values |= _as_written(parts, 0) | _as_written(parts, 1)
        if values:
            (names if NAMED_RE.search(text, max(0, start - 2), start) else wholes).append(values)
        for token, _power in parts:
            pieces = re.findall(r"\d+", token)
            if len(pieces) > 1:
                parts_of_lists += [Decimal(p) for p in pieces]
    spelled_out = YEAR_WORD_RE.sub(" ", text)
    wholes += [{Decimal(VI_WORDS[w.group(0).lower()])} for w in VI_WORD_RE.finditer(spelled_out)]
    wholes += [{Decimal(n)} for n, name in enumerate(MONTHS, 1) if re.search(rf"(?<!\w){name}(?!\w)", text, re.I)]
    return wholes, names, parts_of_lists


def missing_numbers(source: str, output: str, source_lang: str = "en") -> list[str]:
    """The numbers of `source`, as written there, that `output` has no equal value for; empty when all are there."""
    needed = _source_numbers(source, source_lang)
    if not needed:
        return []
    wholes, names, pieces = _translated_values(output)
    present = set(pieces).union(*wholes, *names)
    missing = [spelled for spelled, values, named in needed if named and not values & present]
    for _spelled, values, named in needed:  # what stands for a name in the translation is not there for another number
        if named:
            _take(names, values)
    for spelled, values, named in needed:
        if named or _take(wholes, values) or _take(names, values):
            continue
        piece = next((v for v in pieces if v in values), None)
        if piece is not None:
            pieces.remove(piece)
            continue
        missing.append(spelled)
    return missing
