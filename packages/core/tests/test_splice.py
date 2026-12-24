"""Translating some pages of a long PDF: BabelDOC gets a copy with the other pages emptied, and its pages go back into the full file."""

from pathlib import Path

import pymupdf
import pytest

from twinlex import splice


@pytest.fixture
def paper(tmp_path) -> Path:
    path = tmp_path / "paper.pdf"
    with pymupdf.open() as doc:
        for n in range(5):
            page = doc.new_page(width=400 + n, height=600)
            page.insert_text((50, 80), f"Original page {n + 1}")
        doc[0].insert_link({"kind": pymupdf.LINK_GOTO, "from": pymupdf.Rect(50, 60, 150, 90), "page": 3, "to": pymupdf.Point(0, 0)})
        doc.set_toc([[1, "One", 1], [1, "Four", 4]])
        doc.save(str(path))
    return path


def texts(path: Path) -> list[str]:
    with pymupdf.open(str(path)) as doc:
        return [page.get_text().strip() for page in doc]


def test_light_copy_keeps_page_numbers_and_sizes_but_only_the_chosen_text(paper, tmp_path):
    light = tmp_path / "light.pdf"
    splice.light_copy(paper, [1, 3], light)
    assert texts(light) == ["", "Original page 2", "", "Original page 4", ""]
    with pymupdf.open(str(light)) as doc:
        assert [round(page.rect.width) for page in doc] == [400, 401, 402, 403, 404]
    assert texts(paper) == [f"Original page {n}" for n in range(1, 6)], "the source file is only read"


def test_pages_of_the_light_run_go_back_into_the_full_document(paper, tmp_path):
    light, out = tmp_path / "light.pdf", tmp_path / "out.pdf"
    splice.light_copy(paper, [1], light)
    with pymupdf.open(str(light)) as doc:  # stands in for the translation
        doc[1].insert_text((50, 120), "Trang 2")
        doc.saveIncr()
    splice.splice_pages(paper, light, [1], 5, out)
    assert texts(out) == ["Original page 1", "Original page 2\nTrang 2", "Original page 3", "Original page 4", "Original page 5"]
    with pymupdf.open(str(out)) as doc:
        assert doc.get_toc() == [[1, "One", 1], [1, "Four", 4]] and doc[0].get_links()[0]["page"] == 3
