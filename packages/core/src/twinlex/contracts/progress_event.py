# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from typing import Annotated, Dict, Literal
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
from typing_extensions import TypeAliasType


class ErrorEvent(BaseModel):
    """
    One stdout line of `twinlex translate --progress-json` (`events.Progress`), flushed at once; logs for people go to stderr. Rust (`translate.rs`) parses each line as a `serde_json::Value` and forwards it on `translate://event`; the interface casts it. New keys may be added, existing ones never change meaning.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    type: Literal["error"]
    message: StrictStr
    log_path: StrictStr | None
    """
    Always written; null when there is no log yet.
    """
    cancelled: StrictBool | None = None
    """
    Always written by the current core: the run was cancelled, not failed.
    """
    code: StrictStr | None = None
    """
    May be absent: as `error_code` of `result.json` (`auth`, `plan_limit`, `billing`, `gateway`, `network`, `rate_limit`, `truncated`, `pdf_password`, `pdf_broken`, `pdf_translated`, `disk_full`, `file_access`, `asset_download`...).
    """


class Stage(RootModel[Literal["prepare", "ocr", "glossary", "translate"]]):
    root: Literal["prepare", "ocr", "glossary", "translate"]
    """
    `prepare`: downloading files the run needs and the app does not carry (first use only, once per set of files), before any call that costs money.
    """


class PassUsage(BaseModel):
    """
    Usage of one LLM pass (`LLM.usage_report`).
    """

    model_config = ConfigDict(
        extra="allow",
    )
    prompt_tokens: Annotated[StrictInt, Field(ge=0)]
    completion_tokens: Annotated[StrictInt, Field(ge=0)]
    calls: Annotated[StrictInt, Field(ge=0)]
    cost_usd: StrictFloat | None = None
    """
    Always written; null when a call has no known price (neither the provider nor the catalog has one) or was paid by a plan.
    """
    billing: Literal["api", "plan"] | None = None
    """
    Always written since 2026-12-24, missing before (then `api`): who paid the calls of this pass, an API key or a subscription (`plan`; then `cost_usd` is null because such a call has no price of its own).
    """


class Usage(RootModel[dict[str, PassUsage]]):
    """
    Pass name (`glossary`, `draft`, `review`) to its usage.
    """

    root: dict[str, PassUsage]


class Timing(RootModel[dict[str, StrictFloat]]):
    """
    Seconds per measured step (`glossary_s`, `translate_s`, `toc_s`, `figures_s`, `map_s`, `retouch_s`, `ocr_s`, `vision_s`, `render_s`); a step that did not run is absent.
    """

    root: dict[str, StrictFloat]


ProxyStatsAdditionalProperty = TypeAliasType(
    "ProxyStatsAdditionalProperty", Annotated[StrictInt, Field(ge=0)]
)


class ProxyStats(BaseModel):
    """
    Counters of the review proxy. `reviewed`, `rejected` count requests (batches); `changed`, `reviewed_items`, `changed_items` count paragraphs; `override`, `memory`, `resume`, `llm_items` count paragraphs by source. Counters that appear only when used (e.g. `placeholder_retries`) may be added.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    __annotations__ = {
        "__pydantic_extra__": Dict[str, ProxyStatsAdditionalProperty],
    }
    requests: Annotated[StrictInt | None, Field(ge=0)] = None
    reviewed: Annotated[StrictInt | None, Field(ge=0)] = None
    changed: Annotated[StrictInt | None, Field(ge=0)] = None
    rejected: Annotated[StrictInt | None, Field(ge=0)] = None
    passthrough: Annotated[StrictInt | None, Field(ge=0)] = None
    errors: Annotated[StrictInt | None, Field(ge=0)] = None
    override: Annotated[StrictInt | None, Field(ge=0)] = None
    memory: Annotated[StrictInt | None, Field(ge=0)] = None
    resume: Annotated[StrictInt | None, Field(ge=0)] = None
    llm_items: Annotated[StrictInt | None, Field(ge=0)] = None
    reviewed_items: Annotated[StrictInt | None, Field(ge=0)] = None
    changed_items: Annotated[StrictInt | None, Field(ge=0)] = None


class RejectedOverride(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    id: StrictStr
    """
    Paragraph id of `overrides.json` (the `source_key` when unknown).
    """
    reason: StrictStr


class Page(RootModel[StrictInt]):
    root: Annotated[StrictInt, Field(ge=1)]


class SkippedItem(RootModel[StrictInt]):
    root: Annotated[StrictInt, Field(ge=1)]


class TocReport(BaseModel):
    """
    Two forms: the report of `tocpage.retouch_contents` (`pages`, `skipped`, `scanned`) or `{"error"}` when the step failed. Every key is optional so that both forms (and older files) read.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    pages: list[Page] | None = None
    """
    1-based pages redrawn.
    """
    skipped: list[SkippedItem] | None = None
    """
    1-based contents pages left as they were.
    """
    scanned: StrictBool | None = None
    error: StrictStr | None = None


class FailedFigure(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    page: Annotated[StrictInt, Field(ge=1)]
    error: StrictStr


class LayoutWarning(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    page: Annotated[StrictInt, Field(ge=1)]
    block: Annotated[StrictInt, Field(ge=0)]
    type: StrictStr
    text: StrictStr
    """
    First 60 characters.
    """


class PageText(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    page: Annotated[StrictInt, Field(ge=1)]
    text: StrictStr


class Segment(BaseModel):
    """
    One part of a book (`book.segment_of`). Every key is always written.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    pages: StrictStr | None
    """
    Canonical pages of the part; null for the whole document.
    """
    model: StrictStr | None
    finished_at: StrictStr
    translate_s: StrictFloat
    """
    Seconds of the steps measured in `timing`.
    """
    setup_s: StrictFloat
    """
    The rest of `elapsed_s`.
    """
    glossary_usd: StrictFloat | None
    """
    Null when the price is unknown.
    """
    translate_usd: StrictFloat | None
    """
    Null when the price is unknown.
    """


class FirstRun(BaseModel):
    """
    The keys of the first translation's `result.json` among `model`, `review_model`, `glossary_report`, `glossary_usage`, `usage`, `cost_usd`, `billing`, `elapsed_s`, `finished_at`, `proxy_stats`, `timing` that it had.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    model: StrictStr | None = None
    review_model: StrictStr | None = None
    glossary_report: StrictStr | None = None
    glossary_usage: PassUsage | None = None
    usage: Usage | None = None
    cost_usd: StrictFloat | None = None
    billing: Literal["api", "plan"] | None = None
    elapsed_s: Annotated[StrictInt | None, Field(ge=0)] = None
    finished_at: StrictStr | None = None
    proxy_stats: ProxyStats | None = None
    timing: Timing | None = None


class Box4(RootModel[list[StrictFloat]]):
    root: Annotated[list[StrictFloat], Field(max_length=4, min_length=4)]


class ImagePage(RootModel[StrictInt]):
    root: Annotated[StrictInt, Field(ge=1)]


class UnreadPage(RootModel[StrictInt]):
    root: Annotated[StrictInt, Field(ge=1)]


class StageEvent(BaseModel):
    """
    A stage starts.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    type: Literal["stage"]
    stage: Stage
    message: StrictStr
    cost_usd: StrictFloat | None = None
    """
    Always written: USD spent by this run so far, never decreasing, equal to `result.cost_usd` at the last event before `done`; null when a price is unknown or a plan pays.
    """


class ProgressEvent(BaseModel):
    """
    One stdout line of `twinlex translate --progress-json` (`events.Progress`), flushed at once; logs for people go to stderr. Rust (`translate.rs`) parses each line as a `serde_json::Value` and forwards it on `translate://event`; the interface casts it. New keys may be added, existing ones never change meaning.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    type: Literal["progress"]
    stage: Stage
    percent: Annotated[StrictFloat, Field(ge=0.0, le=100.0)]
    """
    0 to 100, one decimal.
    """
    current: Annotated[StrictInt | None, Field(ge=0)]
    """
    Always written; null when the step only knows a percentage.
    """
    total: Annotated[StrictInt | None, Field(ge=0)]
    """
    Always written; null when the step only knows a percentage.
    """
    message: StrictStr
    cost_usd: StrictFloat | None = None
    """
    Always written, as in `stage`.
    """


class DrawnFigure(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    page: Annotated[StrictInt, Field(ge=1)]
    box: Box4


class FiguresReport(BaseModel):
    """
    Three forms: `{"found": 0, "drawn": []}` when no figure was found, the report of `imagepage.figures.translate_figures` (`found`, `drawn`, `failed`, `skipped_outputs`, `warnings`, `untranslated`), or `{"error"}` when the step failed. Every key is optional so that all forms read.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    found: Annotated[StrictInt | None, Field(ge=0)] = None
    drawn: list[DrawnFigure] | None = None
    failed: list[FailedFigure] | None = None
    skipped_outputs: list[StrictStr] | None = None
    """
    File names of the outputs the labels could not be drawn on.
    """
    warnings: list[LayoutWarning] | None = None
    untranslated: list[PageText] | None = None
    error: StrictStr | None = None


class TranslateResult(BaseModel):
    """
    `<out>/result.json`, written by the core after every run (also failed and cancelled ones, which go to `last-run.json` when a good translation already exists) and the payload of the `done` progress event. Indent 2. Readers: Rust takes single keys out of a `serde_json::Value` (`status`, `finished_at`, `paragraph_map_error`, `run_ids`, `input`, titles); the interface casts it; the core reads it as a dict. Every reader must tolerate older files, so only keys written since `status` exists (2026-11-20) are required; each key's description says whether it is always written (maybe null) or may be absent. Key order depends on the path the run took (image pages, rebuild, append, the no-op rebuild each insert some keys at another point), so the order of `properties` is the order of a plain text run, with the keys of the other paths where they most often appear. Keys typed by a definition may be absent: `timing` (failed early), `glossary_usage` (glossary reused or given), `proxy_stats` (failed before the proxy started), `toc` (contents step off or not reached), `figures` (figure-label step off, not reached or no OCR engine), `usage` (no LLM created yet; then also no `cost_usd`), `first_run` (written by append and rebuild: the first translation's figures).
    """

    model_config = ConfigDict(
        extra="allow",
    )
    version: StrictStr
    """
    Always written: core version.
    """
    status: Literal["ok", "error", "cancelled"]
    """
    Always written. A file without it predates the format and has to be translated again.
    """
    input: StrictStr
    """
    Always written: absolute path of the original PDF.
    """
    out_dir: StrictStr
    """
    Always written: absolute path of the translation directory.
    """
    pages: StrictStr | None
    """
    Always written: pages translated so far (canonical `--pages` string), null for the whole document.
    """
    model: StrictStr
    """
    Always written.
    """
    review_model: StrictStr | None
    """
    Always written; null when the review pass is off.
    """
    qps: StrictFloat | None = None
    """
    Always written since 2026-11-20.
    """
    workers: Annotated[StrictInt | None, Field(ge=0)] = None
    """
    Always written since 2026-11-20.
    """
    source_lang: Literal["en", "ja"] | None = None
    """
    Always written since 2026-11-27; missing before (then English).
    """
    run_id: StrictStr | None = None
    """
    Always written since 2026-11-24: the run that wrote this file.
    """
    run_ids: list[StrictStr] | None = None
    """
    Always written since 2026-11-24: every run still part of this translation (filters `review.jsonl`).
    """
    total_pages: Annotated[StrictInt | None, Field(ge=0)] = None
    """
    May be absent (the run failed before counting pages).
    """
    image_mode: Literal["auto", "overlay", "babeldoc"] | None = None
    """
    May be absent (failed early).
    """
    timing: Timing | None = None
    image_pages: list[ImagePage] | None = None
    """
    May be absent: 1-based pages translated by redrawing an image.
    """
    vision_layer: StrictStr | None = None
    """
    May be absent: PDF with the hidden text layer of the image pages.
    """
    ocr: StrictStr | None = None
    """
    May be absent: path of the OCRed PDF of a scan.
    """
    unread_pages: list[UnreadPage] | None = None
    """
    May be absent: 1-based pages that are pictures and were not read, so they stay as they are. A picture that was read and has no text is not among them.
    """
    glossary_report: StrictStr | None = None
    """
    May be absent: path of the glossary report (not written with `--glossary`).
    """
    glossary_reused: StrictBool | None = None
    """
    May be absent; only `true`.
    """
    glossary_usage: PassUsage | None = None
    glossary: StrictStr | None = None
    """
    May be absent (failed early): path of the glossary CSV used.
    """
    glossary_terms_changed: list[StrictStr] | None = None
    """
    May be absent: user terms that changed since the last successful run.
    """
    glossary_effective: StrictStr | None = None
    """
    May be absent: core glossary merged with `glossary-user.csv`.
    """
    override_rejected: list[RejectedOverride] | None = None
    """
    May be absent: overrides that were not applied.
    """
    proxy_stats: ProxyStats | None = None
    toc: TocReport | None = None
    figures: FiguresReport | None = None
    layout_warnings: list[LayoutWarning] | None = None
    """
    May be absent: redraw warnings of image pages.
    """
    image_untranslated: list[PageText] | None = None
    """
    May be absent.
    """
    image_unchanged: list[PageText] | None = None
    """
    May be absent.
    """
    outputs: list[StrictStr] | None = None
    """
    May be absent (failed before the PDFs existed): absolute paths of `<name>.vi.*.pdf`.
    """
    paragraph_map_llm_items: Annotated[StrictInt | None, Field(ge=0)] = None
    """
    May be absent.
    """
    paragraph_map: StrictStr | None = None
    """
    May be absent: path of `paragraphs.json`.
    """
    paragraph_count: Annotated[StrictInt | None, Field(ge=0)] = None
    """
    May be absent.
    """
    paragraph_map_error: StrictStr | None = None
    """
    May be absent: why no paragraph map was built (the translation is still readable).
    """
    title: StrictStr | None = None
    """
    Always written on success since 2026-11-24; null when unknown.
    """
    title_vi: StrictStr | None = None
    """
    Always written on success since 2026-11-24; null when unknown.
    """
    usage: Usage | None = None
    cost_usd: StrictFloat | None = None
    """
    Written together with `usage`; null when a pass has an unknown price.
    """
    billing: Literal["api", "plan"] | None = None
    """
    Always written together with `usage` since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription. A null `cost_usd` then means that there is no price, not that it is unknown.
    """
    models: list[StrictStr] | None = None
    """
    May be absent: every model that worked on this translation, in order. Written when the run went on with the paragraphs another model had translated before its calls failed; `model` is the last one.
    """
    cost_note: StrictStr | None = None
    """
    May be absent: written when `cost_usd` is null.
    """
    error: StrictStr | None = None
    """
    May be absent: error message of a failed run.
    """
    error_code: StrictStr | None = None
    """
    May be absent: why the run failed, when there is a code for it. Model calls. At once, because no call can succeed any more: `auth`, the key or the sign-in is refused; `plan_limit`, the plan's quota is used up; `billing`, out of money or credits; `gateway`, the model gateway cannot run. At the end, because requests that failed after their retries left paragraphs untranslated: `network`, `rate_limit`, `internal`, or `bad_request` or `truncated` (answers cut at the model's length limit) when nothing was translated at all. In every case the next run translates only what is missing. Files: `disk_full`, `file_access` (no permission, or another program holds the file). `asset_download`: a file the run needs first could not be downloaded; nothing was paid for. An input PDF refused before the run (`pdf_password`, `pdf_broken`, `pdf_translated`) writes no result.json: those codes come only with the `error` event. Other values may be added.
    """
    elapsed_s: Annotated[StrictInt, Field(ge=0)]
    """
    Always written: whole seconds.
    """
    segments: list[Segment] | None = None
    """
    Written on success since 2026-11-23: parts of a book translated in parts; missing before (then one part).
    """
    finished_at: StrictStr
    """
    Always written: ISO 8601 with offset.
    """
    book_rev: Annotated[StrictInt | None, Field(ge=0)] = None
    """
    May be absent (then 0): commit count of the book, as in `paragraphs.json`.
    """
    rebuild: StrictBool | None = None
    """
    May be absent; only `true` after a rebuild.
    """
    rebuilt_pages: StrictStr | None = None
    """
    May be absent: pages rebuilt by the last rebuild (empty when nothing had to be rebuilt).
    """
    appended: StrictStr | None = None
    """
    May be absent: pages of the last append.
    """
    retranslated: StrictStr | None = None
    """
    May be absent: already translated pages that the last append translated again (`--retranslate`).
    """
    retranslate_mode: Literal["reuse", "fresh"] | None = None
    """
    May be absent: how those pages were translated again; `reuse` (translation memory first) or `fresh` (sent to the LLM again).
    """
    source_sha256: StrictStr | None = None
    """
    May be absent: sha256 of the original PDF (append and rebuild).
    """
    first_run: FirstRun | None = None


class DoneEvent(BaseModel):
    """
    The run finished; written after the `runs.jsonl` line.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    type: Literal["done"]
    result: TranslateResult


class TranslateEvent(RootModel[StageEvent | ProgressEvent | DoneEvent | ErrorEvent]):
    root: Annotated[
        StageEvent | ProgressEvent | DoneEvent | ErrorEvent,
        Field(discriminator="type", title="TranslateEvent"),
    ]
    """
    One stdout line of `twinlex translate --progress-json` (`events.Progress`), flushed at once; logs for people go to stderr. Rust (`translate.rs`) parses each line as a `serde_json::Value` and forwards it on `translate://event`; the interface casts it. New keys may be added, existing ones never change meaning.
    """
