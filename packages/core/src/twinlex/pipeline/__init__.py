"""Chains the steps into one translation run: read the text of image pages (Apple Vision or RapidOCR, or RapidOCR OCR for a scan) → pass 0
(glossary) → translate through the review proxy (pdf2zh_next for pages with text, redraw for image pages) → the Vietnamese PDF.

Layout: `entry.translate` (the command's entry point) → `orchestrator._run` (one run) → `orchestrator.translate_steps` calls the steps in
`steps/` with a `RunContext`; `rebuild._rebuild` is the rebuild path. The names below are the interface other modules and tests use."""

from ..events import Progress
from .context import MEMORY_FILE, MEMORY_TMP, REBUILD_KEEP, REBUILD_SEED, REVIEW_FILE, RunContext, TranslateOptions
from .entry import _resolve_source_lang, translate
from .orchestrator import _run, previous_ok, prune_review_log, translate_steps
from .rebuild import _rebuild, _rebuild_nothing
from .run_log import NOISY_LOGGERS
from .steps.detect import _resume_fingerprint
from .steps.figures import _figure_step
from .steps.finalize import document_title
from .steps.translate import babeldoc_cache_dir, build_pdf2zh_settings, run_pdf2zh

__all__ = [
    "MEMORY_FILE",
    "MEMORY_TMP",
    "NOISY_LOGGERS",
    "REBUILD_KEEP",
    "REBUILD_SEED",
    "REVIEW_FILE",
    "Progress",
    "RunContext",
    "TranslateOptions",
    "_figure_step",
    "_rebuild",
    "_rebuild_nothing",
    "_resolve_source_lang",
    "_resume_fingerprint",
    "_run",
    "babeldoc_cache_dir",
    "build_pdf2zh_settings",
    "document_title",
    "previous_ok",
    "prune_review_log",
    "run_pdf2zh",
    "translate",
    "translate_steps",
]
