"""Documents of the pipeline scenarios (rebuild, append, runs ledger, progress events, paragraph map).

The scenarios used to run only on samples/bert/bert.pdf, which is gitignored. Each check now reads the few
document-specific facts it relies on (file stem, page count, title, glossary terms, paragraph-count thresholds) from a
`Book`, so the same check runs on:

  - `synthetic_book()`: 10 pages built at test time. Pages 1-2 are tools/golden/fixtures/text.pdf (title, abstract,
    two columns, a formula paragraph with placeholders); pages 3-10 are generated prose. The late term ("tokenizer")
    only occurs on pages 3-4, like "wordpiece" in BERT. The thresholds are about 80 % of what the pipeline produces.
  - `bert_book()`: the real paper, with exactly the constants of the old scripts.

Only the scenarios marked `on_the_real_book_too` run on the real paper: it takes minutes per scenario, and the others check
the same logic on the synthetic book.

All synthetic text is written for this project.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

import pymupdf
import pytest

from support.paths import FIXTURES

on_the_real_book_too = pytest.mark.parametrize(
    "book", ["synthetic", pytest.param("bert", marks=pytest.mark.samples)], indirect=True, scope="session"
)


@dataclass(frozen=True)
class Book:
    name: str
    pdf: Path
    pages: int  # page count of the PDF
    title: str  # part of the title paragraph on page 1 (result.json `title`)
    first_terms: tuple[str, str]  # glossary terms that occur on pages 1-2 (and again later)
    late_term: str  # glossary term that occurs on pages 3-4 but not on pages 1-2
    edit_term: str  # user glossary term found in at least 3 paragraphs of pages 1-3
    busy_term: str  # second user glossary term that forces many paragraphs of pages 1-3 back to the LLM
    min_items_p12: int  # paragraphs of pages 1-2 are more than this
    min_items_p3: int  # paragraphs of page 3 are more than this
    min_items_p123: int  # paragraphs of pages 1-3 are more than this
    extra_terms: tuple[str, ...] = ()  # more stub terms that no check reads (kept from the old scripts)

    @property
    def stem(self) -> str:
        return self.pdf.stem

    def out_name(self, kind: str) -> str:
        """Output file name: `mono`, `glossary` (…glossary.csv) and so on."""
        return {"mono": f"{self.stem}.vi.mono.pdf"}.get(kind, f"{self.stem}.{kind}")

    @property
    def stub_terms(self) -> str:
        """`--terms` of the stub: every glossary term the scenarios look for."""
        return ",".join((*self.first_terms, *self.extra_terms, self.late_term))


def bert_book(pdf: Path) -> Book:
    return Book(
        name="bert",
        pdf=pdf,
        pages=16,
        title="Bidirectional Transformers",
        first_terms=("language model", "masked"),
        late_term="wordpiece",
        edit_term="bidirectional",
        busy_term="transformer",
        min_items_p12=20,
        min_items_p3=10,
        min_items_p123=40,
        extra_terms=("cloze",),
    )


# Pages 3-10: (heading, topic). The topic is the subject of every sentence of the page, so each paragraph is distinct.
_PAGES = [
    ("7 Tokenizer Choices", "the subword tokenizer"),
    ("8 Tokenizer Errors", "a tokenizer trained on reports"),
    ("9 Caption Handling", "the caption detector"),
    ("10 Table Cells", "the table cell merger"),
    ("11 Reading Order", "the reading order model"),
    ("12 Footnotes", "the footnote linker"),
    ("13 Cost Accounting", "the cost tracker"),
    ("14 Future Directions", "the review pass"),
]
_SENTENCES = [
    "In our setting {t} has to cope with long reports whose pages mix running text, short labels and dense lists.",
    "We describe how {t} behaves when the router sends it blocks that were cut across a column break.",
    "A careful reading of the failures shows that {t} rarely breaks on clean text but struggles with noisy scans.",
    "The authors of the reports never expected their documents to be translated, so {t} sees many odd layouts.",
    "When the translation model receives the output of {t}, small mistakes early on grow into wrong sentences.",
    "We therefore keep {t} simple and let a second pass correct the few cases that it cannot handle alone.",
    "Readers of the translated pages mostly notice the places where {t} merged two blocks that belong apart.",
    "Compared with a hand written rule set, {t} needs less upkeep and adapts to new publishers without help.",
    "Each decision of {t} is logged, so that a reviewer can later see why a block ended up where it did.",
    "Most of the remaining errors of {t} come from pages where the original layout was already ambiguous.",
]
_PARAGRAPHS_PER_PAGE = 5
_SYNTHETIC_PAGES = 2 + len(_PAGES)


def synthetic_book(workdir: Path) -> Book:
    pdf = workdir / "paper.pdf"
    if not pdf.is_file():
        build_synthetic_pdf(pdf)
    return Book(
        name="synthetic",
        pdf=pdf,
        pages=_SYNTHETIC_PAGES,
        title="Sparse Routing",
        first_terms=("router", "translation model"),
        late_term="tokenizer",
        edit_term="router",
        busy_term="model",
        min_items_p12=12,
        min_items_p3=4,
        min_items_p123=16,
    )


def build_synthetic_pdf(path: Path) -> None:
    doc = pymupdf.open()
    with pymupdf.open(str(FIXTURES / "text.pdf")) as text:
        doc.insert_pdf(text)
    outline = [[1, "Sparse Routing for Efficient Document Translation", 1], [1, "4 Discussion", 2]]
    for index, (heading, topic) in enumerate(_PAGES):
        page = doc.new_page(width=612, height=792)
        if page.insert_textbox(pymupdf.Rect(72, 72, 540, 96), heading, fontsize=12, fontname="tibo") < 0:
            raise ValueError(f"heading does not fit on page {index + 3}")
        y = 104.0
        for i in range(_PARAGRAPHS_PER_PAGE):
            picks = [_SENTENCES[(index + i * 3 + k) % len(_SENTENCES)] for k in range(3)]
            body = " ".join(s.format(t=topic) for s in picks)
            body = body[0].upper() + body[1:]
            rect = pymupdf.Rect(72, y, 540, y + 120)
            left = page.insert_textbox(rect, body, fontsize=10, fontname="tiro", align=pymupdf.TEXT_ALIGN_JUSTIFY)
            if left < 0:
                raise ValueError(f"paragraph does not fit on page {index + 3}")
            y += 120 - left + 12
        outline.append([1, heading, index + 3])
    doc.set_toc(outline)
    doc.save(str(path), garbage=3, deflate=True)
    doc.close()
