"""The single rule for "does this text contain this glossary term". Every place that picks terms or paragraphs uses it; the app has the
same rule in packages/contracts/rust/src/term_match.rs, and both run the cases of packages/contracts/fixtures/term-match-cases.json.

An occurrence has one of two levels, because a wrong answer costs differently in each place:

- "word": the term is a word of the text, on its own or with an ending ("planning" for "plan", "SMEs" for "SME").
- "inside": the term is long enough not to be there by chance, but the word starts before it. That is a compound ("redesign" for
  "design"), words the PDF glued together ("trainedmodels" for "model"), or another word ("factor" for "actor").

A paragraph that is not translated again keeps the old term in the book, so the core counts both levels (`contains`). A wrong row in the
app's list of a paragraph's terms misleads the reader, so the app lists only "word".

A short term or an abbreviation is easily part of an unrelated word ("AF" in "after", "UAT" in "evaluation"): it only counts as a word.
Japanese is written without spaces, so a Japanese character at an end of the term matches next to anything.
"""

from collections.abc import Iterable
from functools import lru_cache
from typing import Literal

import regex

from .cjk import strip_cjk_spaces

Occurrence = Literal["word", "inside"]

# A term with this many letters is hardly found in unrelated words by chance. An abbreviation can be any run of letters, so it needs more.
LONG = 4
LONG_ABBREVIATION = 6

_STYLE_TAG_RE = regex.compile(r"</?style[^>]*>")
_PLACEHOLDER_RE = regex.compile(r"\{v?\p{Nd}+\}")
_LETTER = r"\p{Script=Latin}"
_LETTER_RE = regex.compile(_LETTER)
_LETTERS_RE = regex.compile(rf"{_LETTER}+")
_DIGIT_RE = regex.compile(r"\p{Nd}")
_LOWER_RE = regex.compile(r"\p{Ll}")
_UPPER_RE = regex.compile(r"\p{Lu}")
_ABBREVIATION_RE = regex.compile(rf"{_LETTER}\p{{Lu}}")  # a capital after another letter: "AF", "BERT", "AdamW"


def searchable(raw: str) -> str:
    """The text to look for terms in: without style tags, formula placeholders and the spaces a line break leaves between two Japanese
    characters. Otherwise "ID" and "style" would be found in every `<style id='1'>`."""
    return strip_cjk_spaces(_PLACEHOLDER_RE.sub(" ", _STYLE_TAG_RE.sub("", raw)))


class _Term:
    def __init__(self, source: str):
        self.text = " ".join(strip_cjk_spaces(source).split())
        letters = len(_LETTER_RE.findall(self.text))
        self.abbreviation = _ABBREVIATION_RE.search(self.text) is not None
        self.long = letters >= (LONG_ABBREVIATION if self.abbreviation else LONG)
        self.pattern = regex.compile(r"\s+".join(map(regex.escape, self.text.split())), regex.IGNORECASE)
        last = regex.escape(self.text[-1:])
        endings = "s|d" if last in ("e", "E") else rf"e?s|{last}?(?:ed|ing)"
        self.endings = regex.compile(endings, regex.IGNORECASE) if letters >= LONG - 1 and _LETTER_RE.match(last) else None

    def starts_word(self, hit: str, before: str) -> bool:
        if _LETTER_RE.match(hit):  # a capital after a small letter starts a word too: "EncoderandDecoder", "BiLSTM"
            return not _LETTER_RE.match(before) or bool(_LOWER_RE.match(before) and _UPPER_RE.match(hit))
        return not (_DIGIT_RE.match(hit) and _DIGIT_RE.match(before))

    def ends_word(self, hit: str, after: str) -> bool:
        if _DIGIT_RE.match(hit[-1]):
            return not _DIGIT_RE.match(after)
        following = _LETTERS_RE.match(after) if _LETTER_RE.match(hit[-1]) else None
        rest = following.group() if following else ""
        return (
            not rest
            or self.long
            or bool(_LOWER_RE.match(hit[-1]) and _UPPER_RE.match(rest))
            or (self.abbreviation and " ".join(hit.split()) == self.text)  # "SMEs", "BERTBASE", but not "after" for "AF"
            or (self.endings is not None and self.endings.fullmatch(rest) is not None)
        )

    def occurrence(self, text: str) -> Occurrence | None:
        inside = False
        for m in self.pattern.finditer(text) if self.text else ():
            hit = m.group()
            if self.ends_word(hit, text[m.end() :]):
                if self.starts_word(hit, text[max(0, m.start() - 1) : m.start()]):
                    return "word"
                inside = inside or (self.long and _LETTER_RE.match(hit) is not None)
        return "inside" if inside else None


_term = lru_cache(maxsize=4096)(_Term)


def occurrence(source: str, text: str) -> Occurrence | None:
    """How the term `source` occurs in `text` (from `searchable`), None when it does not."""
    return _term(source).occurrence(text)


def contains(raw: str, sources: Iterable[str]) -> bool:
    """Whether the raw source text `raw` contains one of the terms `sources`, at either level."""
    text = searchable(raw)
    return any(occurrence(s, text) for s in sources)
