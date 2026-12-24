"""Translate some pages of a long PDF without paying for the others: give BabelDOC a light copy, then splice its pages back.

BabelDOC reads, redraws and saves every page of its input, even those outside `--pages`, so the time for one page grew with the size of
the book. `light_copy` keeps the page count, so page numbers stay the same everywhere, and empties the other pages.

`splice_pages` takes the translated pages of the new file and puts them into the book's file while keeping the book's page objects:
only `/Contents`, `/Resources` and the page size are replaced. That way the PDF outline and link destinations, which point at page
objects, are left untouched. "Delete the page, then insert a page" makes PyMuPDF drop outline entries and links that point at the
deleted page.
"""

from pathlib import Path

import pikepdf

# parts of the catalog that point into every page of the document; BabelDOC does not need them and the book's own file keeps them
_CATALOG_EXTRAS = ("/StructTreeRoot", "/Outlines", "/Names", "/Dests", "/OpenAction", "/PageLabels", "/AcroForm", "/Metadata")


def page_count(pdf: Path) -> int:
    with pikepdf.open(str(pdf)) as doc:
        return len(doc.pages)


def light_copy(source: Path, pages: list[int], out: Path) -> None:
    """Write `out` = `source` with every page outside `pages` (0-based) emptied. Page sizes and page numbers stay the same."""
    keep = set(pages)
    with pikepdf.open(str(source)) as doc:
        for index, page in enumerate(doc.pages):
            if index in keep:
                continue
            page.obj["/Contents"] = doc.make_stream(b"")
            page.obj["/Resources"] = pikepdf.Dictionary()
            for key in ("/Annots", "/Thumb", "/B", "/StructParents", "/Metadata", "/PieceInfo"):
                if key in page.obj:
                    del page.obj[key]
        for key in _CATALOG_EXTRAS:
            if key in doc.Root:
                del doc.Root[key]
        doc.save(str(out))


def splice_pages(base: Path, new: Path, pages: list[int], total: int, out: Path) -> None:
    """Write `out` = `base` with the original pages `pages` (0-based) taken from `new`.

    On error (the two files' page counts do not match, a corrupt file) nothing is written to `out`."""
    with pikepdf.open(str(base)) as book, pikepdf.open(str(new)) as fresh:
        if not len(book.pages) == len(fresh.pages) == total:
            raise ValueError(f"số trang không khớp: cuốn sách {len(book.pages)}, bản mới {len(fresh.pages)}, bản gốc {total}")

        def indirect(obj: pikepdf.Object) -> pikepdf.Object:
            return obj if obj.is_indirect else fresh.make_indirect(obj)  # copy_foreign only accepts indirect objects

        for index in pages:
            if not 0 <= index < total:
                raise ValueError(f"trang {index + 1} ngoài tài liệu ({total} trang)")
            dst, src = book.pages[index], fresh.pages[index]
            dst.obj["/Contents"] = book.copy_foreign(indirect(src.obj["/Contents"]))
            dst.obj["/Resources"] = book.copy_foreign(indirect(src.obj["/Resources"] if "/Resources" in src.obj else src.resources))
            for key in ("/MediaBox", "/CropBox"):
                if key in src.obj:
                    dst.obj[key] = pikepdf.Array([float(v) for v in src.obj[key]])
                elif key in dst.obj:
                    del dst.obj[key]
            if "/Rotate" in src.obj:
                dst.obj["/Rotate"] = int(src.obj["/Rotate"])
            elif "/Rotate" in dst.obj:
                del dst.obj["/Rotate"]
            # The old page's links point at the old text: drop them; the new page brings its own annotations (BabelDOC keeps very few)
            if "/Annots" in dst.obj:
                del dst.obj["/Annots"]
            if "/Annots" in src.obj:
                dst.obj["/Annots"] = book.copy_foreign(indirect(src.obj["/Annots"]))
        for index in pages:  # the other pages did not change; going through a whole book takes longer than the rest of the splicing
            book.pages[index].remove_unreferenced_resources()
        tmp = out.with_name(out.name + ".tmp")
        packed = out.with_name(out.name + ".packed")
        try:
            book.save(str(tmp), compress_streams=True, object_stream_mode=pikepdf.ObjectStreamMode.generate)
            _compact(tmp, packed)
            packed.replace(out)
        finally:
            tmp.unlink(missing_ok=True)
            packed.unlink(missing_ok=True)


def _compact(src: Path, dst: Path) -> None:
    """Merge the font subsets that each run embeds separately and drop orphaned objects. Without this step the file grows by about
    0.45 MB per chapter; with it the file is smaller than the original (measured on optimization.pdf, text and drawings identical).
    On an unusual-font error the unmerged file is kept."""
    import pymupdf

    with pymupdf.open(str(src)) as doc:
        try:
            doc.subset_fonts()
        except Exception:  # noqa: BLE001 - no fonttools or an unusual font: accept a larger file
            pass
        doc.save(str(dst), garbage=4, deflate=True)
