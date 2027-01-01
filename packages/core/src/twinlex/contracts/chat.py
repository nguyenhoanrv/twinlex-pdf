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


class ChatRole(RootModel[Literal["user", "assistant"]]):
    root: Literal["user", "assistant"]


class ChatScope(RootModel[Literal["passage", "book"]]):
    root: Literal["passage", "book"]
    """
    `passage`: the open passage, its summary and the glossary; `book`: excerpts found in the whole book.
    """


class ChatCitation(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    n: Annotated[StrictInt, Field(ge=0, le=4294967295)]
    """
    Number of the `[n]` marker in the answer, from 1. 0 is rejected by Rust `check_items` and the interface, not by the shape.
    """
    page: Annotated[StrictInt, Field(ge=0, le=4294967295)]
    """
    1-based page number of the cited excerpt. Page 0 is rejected by Rust `check_items` and the interface, not by the shape.
    """
    paragraph_id: StrictStr | None = None
    """
    May be absent (page not translated, or no paragraph matched): paragraph of the translation the excerpt belongs to.
    """
    translated: StrictBool
    """
    Whether the page was translated when the answer was given.
    """
    box: Annotated[list[StrictFloat] | None, Field(max_length=4, min_length=4)] = None
    """
    May be absent: box of the cited excerpt on the original page, `[x0, y0, x1, y1]` normalized 0..1 in the frame of `paragraphs.json` `src_box` (unrotated CropBox, top-left origin). Once the page gets translated, the app joins it to the paragraph it overlaps most.
    """


class ChatEntry(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    id: StrictStr
    """
    Non-empty (checked by Rust `check_items`).
    """
    role: ChatRole
    content: StrictStr
    paragraph_id: StrictStr | None = None
    """
    May be absent: paragraph used as context of a user message.
    """
    quote: StrictStr | None = None
    """
    May be absent: selection quoted at the top of a user message.
    """
    scope: ChatScope | None = None
    """
    May be absent (an answer about the open passage): what an assistant answer was grounded on.
    """
    citations: list[ChatCitation] | None = None
    """
    May be absent (no citation): the `[n]` markers of an assistant answer and the place each one points to. Book excerpts are never stored.
    """
    created_at: StrictStr
    """
    ISO 8601.
    """


class ChatFile(BaseModel):
    """
    `<out>/chat.json`: the "Ask AI" conversation of one translation. Written by the app (Rust `save_chat`, compact JSON plus a newline); read by Rust (strict) and the interface (`sanitizeChat`, field by field). The core never reads it.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    version: Annotated[StrictInt, Field(ge=0, le=4294967295)]
    """
    Format version, always 2 (assistant answers may carry `scope` and `citations`). Version 1 had neither field; Rust upgrades it on read (the file is only rewritten when the conversation changes), the interface does not check the version.
    """
    messages: list[ChatEntry]
