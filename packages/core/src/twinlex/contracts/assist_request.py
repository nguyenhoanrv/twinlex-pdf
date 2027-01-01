# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from pydantic import BaseModel, ConfigDict, Field, RootModel, StrictStr
from typing import Annotated, Literal


class CancelRequest(BaseModel):
    """
    One stdin line of `twinlex assist --stdio`. Written only by Rust (`assist.rs` `prepare_ask`, `cancel_line`) after its own checks, never by the interface; read by the core (`assist.Assistant.handle_line`, key by key: unknown keys are ignored, a bad request gets an `error` event and the session goes on). Lines are under 4 MB.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    id: Annotated[StrictStr, Field(max_length=100, min_length=1)]
    type: Literal["cancel"]


class ChatMessage(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    role: Literal["user", "assistant"]
    content: StrictStr


class AskRequest(BaseModel):
    """
    One stdin line of `twinlex assist --stdio`. Written only by Rust (`assist.rs` `prepare_ask`, `cancel_line`) after its own checks, never by the interface; read by the core (`assist.Assistant.handle_line`, key by key: unknown keys are ignored, a bad request gets an `error` event and the session goes on). Lines are under 4 MB.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    id: Annotated[StrictStr, Field(max_length=100, min_length=1)]
    """
    1 to 100 characters, unique among the pending requests.
    """
    type: Literal["ask"]
    mode: Literal["explain", "chat"]
    model: StrictStr | None = None
    """
    May be absent: then `TWINLEX_MODEL` of the env file, then the default model.
    """
    out_dir: StrictStr
    """
    Canonical path of a known translation directory.
    """
    selection: StrictStr
    """
    Always written by Rust (empty when none); explain needs it non-empty.
    """
    paragraph_id: StrictStr | None = None
    """
    May be absent.
    """
    side: Literal["src", "dst"] | None = None
    """
    May be absent.
    """
    messages: list[ChatMessage]
    """
    Always written by Rust (empty for explain). Chat: history, the last one from the user.
    """
    scope: Literal["passage", "book"] | None = None
    """
    May be absent (`passage`). `passage`: the open passage, its summary and the glossary; `book` (chat only): the core searches the whole book and sends only the excerpts it found.
    """
    pdf: StrictStr | None = None
    """
    Present with `scope` `book` only: absolute path of the original PDF of the book being read. Rust fills it from the PDF it opened next to `out_dir` (never from the interface) and checks that `out_dir` is that PDF's `<name>-vi/` folder; the core reads it only to build the book index.
    """


class AssistRequest(RootModel[AskRequest | CancelRequest]):
    root: Annotated[
        AskRequest | CancelRequest, Field(discriminator="type", title="AssistRequest")
    ]
    """
    One stdin line of `twinlex assist --stdio`. Written only by Rust (`assist.rs` `prepare_ask`, `cancel_line`) after its own checks, never by the interface; read by the core (`assist.Assistant.handle_line`, key by key: unknown keys are ignored, a bad request gets an `error` event and the session goes on). Lines are under 4 MB.
    """
