# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from pydantic import BaseModel, ConfigDict, Field, StrictInt, StrictStr
from typing import Annotated


class OverrideItem(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    source_key: StrictStr
    """
    Key of the source text the proxy receives (`memory.source_key`), from the paragraph's `source_key`; non-empty.
    """
    src_text: StrictStr
    """
    Source text, only for people reading the file.
    """
    translation: StrictStr
    """
    Raw translation (keeps the `{vN}` placeholders and `<style>` tags), checked by `review.override_problem`.
    """


class OverridesFile(BaseModel):
    """
    `<out>/overrides.json`: the user's translation of single paragraphs, applied by the core on every run. Written by the app (Rust `save_overrides`, keys sorted, compact JSON plus a newline); read by Rust (strict), the interface (`sanitizeOverrides`, item by item) and the core (`edits.load_overrides`, item by item: a malformed item is reported in `override_rejected`).
    """

    model_config = ConfigDict(
        extra="allow",
    )
    version: Annotated[StrictInt, Field(ge=0, le=4294967295)]
    """
    Format version, always 1.
    """
    items: dict[str, OverrideItem]
    """
    Paragraph id (from `paragraphs.json`, non-empty) to its override.
    """
