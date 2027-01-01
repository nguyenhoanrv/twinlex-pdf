# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from pydantic import (
    BaseModel,
    ConfigDict,
    Field,
    RootModel,
    StrictFloat,
    StrictInt,
    StrictStr,
)
from typing import Annotated, Literal


class Box4(RootModel[list[StrictFloat]]):
    """
    Normalized rectangle [x0, y0, x1, y1] in 0..1 of the unrotated CropBox, origin top left, 5 decimals.
    """

    root: Annotated[list[StrictFloat], Field(max_length=4, min_length=4)]
    """
    Normalized rectangle [x0, y0, x1, y1] in 0..1 of the unrotated CropBox, origin top left, 5 decimals.
    """


class ParagraphRecord(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    id: StrictStr
    """
    `p<page>-<index, 2 digits>-<6 hex of the source text hash>`.
    """
    page: Annotated[StrictInt, Field(ge=1)]
    """
    1-based.
    """
    kind: Literal["body", "toc", "image"]
    layout_label: StrictStr | None = None
    """
    Always written since 2026-11-24 (missing before): BabelDOC layout label (`title`, `text`, `caption`...); null for `toc` and `image`, and when BabelDOC gave none.
    """
    src_box: Box4
    dst_boxes: list[Box4]
    src_text: StrictStr
    dst_text: StrictStr
    """
    Readable translation (style tags removed, placeholders replaced).
    """
    source_key: StrictStr
    src_raw: StrictStr
    """
    Source text exactly as the proxy received it (with placeholders).
    """
    dst_raw: StrictStr
    """
    Raw translation with placeholders: what the app's editor shows.
    """


class ParagraphMapFile(BaseModel):
    """
    `<out>/paragraphs.json`, the paragraph map (`parmap.write_map`): for each paragraph, its boxes on the original and on the translation and both texts. Written by the core (indent 1); read by Rust (`load_paragraph_map`: only checks `version` 1 and a `paragraphs` array, then passes the JSON through), the interface (`parseParagraphMap`, record by record) and the core. Up to 64 MB.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    version: Annotated[StrictInt, Field(ge=0)]
    """
    Always 1.
    """
    source_pdf: StrictStr
    """
    File name of the original PDF.
    """
    run_started_at: StrictStr
    """
    ISO 8601 with offset.
    """
    generator: StrictStr
    """
    Which rules found the paragraphs: `twinlex <version>` BabelDOC's own, `twinlex-engine <version>` those of the Rust engine. A paragraph that is found differently has another `source_key`, so a document keeps the rules of its first translation.
    """
    paragraphs: list[ParagraphRecord]
    """
    Sorted by page, then by the index in the id.
    """
    book_rev: Annotated[StrictInt | None, Field(ge=0)] = None
    """
    May be absent (then 0): commit count of a book translated in parts, equal to `result.json` `book_rev` when both files belong to the same commit.
    """
