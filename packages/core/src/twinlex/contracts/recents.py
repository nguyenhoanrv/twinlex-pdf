# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from typing import Annotated, Literal
from pydantic import BaseModel, ConfigDict, Field, RootModel, StrictInt, StrictStr


class RecentStatus(RootModel[Literal["new", "ok", "error", "needs_retranslate"]]):
    root: Literal["new", "ok", "error", "needs_retranslate"]
    """
    `new`: opened but never translated; `needs_retranslate`: `result.json` is not in the core's current format.
    """


class RecentEntry(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    pdf: StrictStr
    """
    Absolute path of the original PDF.
    """
    out_dir: StrictStr
    """
    Absolute path of the translation directory.
    """
    date: StrictStr
    """
    ISO 8601 date of the translation.
    """
    total_pages: Annotated[StrictInt | None, Field(ge=0, le=4294967295)] = None
    """
    Always written (null when unknown); read as optional.
    """
    model: StrictStr | None = None
    """
    Always written (null when unknown); read as optional.
    """
    pages: StrictStr | None = None
    """
    Always written: translated pages as a `--pages` string, null for the whole document; read as optional.
    """
    status: RecentStatus
    opened_at: StrictStr
    """
    ISO 8601 time of the last opening; the library is sorted by it.
    """
    last_page: Annotated[StrictInt | None, Field(ge=0, le=4294967295)] = None
    """
    Always written (null when never read); missing in older files. 1-based page being read, set only by `set_last_page`.
    """
    last_read_at: StrictStr | None = None
    """
    Always written (null when never read); missing in older files.
    """
    title: StrictStr | None = None
    """
    Always written (null when unknown); missing in older files. Title from `result.json`, cleaned and cut to 300 characters.
    """
    title_vi: StrictStr | None = None
    """
    Always written (null when unknown); missing in older files.
    """
    added_at: StrictStr | None = None
    """
    ISO 8601 time the item entered the library; missing in items added by older versions (never written as null).
    """


class RecentsFile(RootModel[list[RecentEntry]]):
    """
    `recents.json` in the app's data directory: the library. Written and read only by Rust (`recents.rs`); the interface gets `RecentView` items over IPC. Each item is read on its own: an item this version cannot read is kept verbatim and written back, so items may carry unknown keys.
    """

    root: Annotated[list[RecentEntry], Field(title="RecentsFile")]
    """
    `recents.json` in the app's data directory: the library. Written and read only by Rust (`recents.rs`); the interface gets `RecentView` items over IPC. Each item is read on its own: an item this version cannot read is kept verbatim and written back, so items may carry unknown keys.
    """
