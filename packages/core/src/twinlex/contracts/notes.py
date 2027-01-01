# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from typing import Annotated, Literal
from pydantic import (
    BaseModel,
    ConfigDict,
    Field,
    RootModel,
    StrictBool,
    StrictFloat,
    StrictInt,
    StrictStr,
)


class Side(RootModel[Literal["src", "dst"]]):
    root: Literal["src", "dst"]
    """
    Which PDF: `src` the original, `dst` the translation.
    """


class HighlightColor(RootModel[Literal["yellow", "blue", "red", "green"]]):
    root: Literal["yellow", "blue", "red", "green"]
    """
    yellow: key point, blue: to review, red: mistranslated, green: to remember.
    """


class Box4(RootModel[list[StrictFloat]]):
    """
    Normalized rectangle [x0, y0, x1, y1] in 0..1, origin top left.
    """

    root: Annotated[list[StrictFloat], Field(max_length=4, min_length=4)]
    """
    Normalized rectangle [x0, y0, x1, y1] in 0..1, origin top left.
    """


class Highlight(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    id: StrictStr
    """
    Non-empty (checked by Rust `check_items`, not by the shape).
    """
    paragraph_id: StrictStr
    """
    Paragraph of `paragraphs.json`; empty when the highlight was made without a paragraph map or outside every paragraph.
    """
    side: Side
    page: Annotated[StrictInt, Field(ge=0, le=4294967295)]
    """
    1-based page number. Page 0 is rejected by Rust `check_items`, the interface and the core, not by the shape.
    """
    color: HighlightColor
    rects: list[Box4]
    """
    Rectangles in the page's rotated view; the interface keeps at most 500.
    """
    text: StrictStr
    """
    Selected text (the interface keeps at most 4000 characters).
    """
    offset: Annotated[StrictInt, Field(ge=-1)]
    """
    Position of `text` in the paragraph's text; -1 when unknown.
    """
    note: StrictStr | None = None
    """
    May be absent (no note). Never empty when written by the interface.
    """
    created_at: StrictStr
    """
    ISO 8601.
    """
    needs_review: StrictBool | None = None
    """
    May be absent; written only as `true` (text no longer found after a rebuild, the highlight now covers the whole paragraph).
    """


class NotesFile(BaseModel):
    """
    `<out>/notes.json`: highlights and notes of one translation. Written by the app (Rust `save_notes`, compact JSON plus a newline); read by Rust (strict: unknown keys and other versions are rejected), the interface (`sanitizeNotes`, field by field) and the core (`annotate.py`, item by item).
    """

    model_config = ConfigDict(
        extra="allow",
    )
    version: Annotated[StrictInt, Field(ge=0, le=4294967295)]
    """
    Format version, always 2 (highlights with a color). Version 1 had no `color`; Rust and the core reject it, the interface drops its items.
    """
    highlights: list[Highlight]
