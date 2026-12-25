"""Options of the `translate` command and `RunContext`, the state of one `_run` call that the steps in `steps/` read and write."""

from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from .. import edits
from ..config import Settings
from ..contracts_io import RunResult
from ..events import Progress
from ..memory import TranslationMemory
from ..review import ProxyState
from ..runs import Run

MEMORY_FILE = "translations.json"
MEMORY_TMP = ".translations.new.json"
REVIEW_FILE = "review.jsonl"
REBUILD_KEEP = {edits.OVERRIDES_FILE, edits.USER_GLOSSARY_FILE, "notes.json", "chat.json"}  # the app's files: a rebuild does not touch them
REBUILD_SEED = ["translations.json", edits.OVERRIDES_FILE, edits.USER_GLOSSARY_FILE, edits.APPLIED_FILE]
# The translate stage reaches this percent when the text is translated and laid out; the rest is the work `RunContext.finishing` reports.
# The app knows the number too: `FINISHING_FROM` in apps/desktop/src/library/job-view.ts.
TRANSLATED = 95.0


@dataclass
class TranslateOptions:
    out_dir: Path | None = None
    glossary: Path | None = None  # an existing CSV: skip pass 0
    core: Path | None = None  # domain table; defaults to data/ai-vi.csv
    review: bool = True  # review every translated paragraph with a second LLM call; the glossary is always reviewed
    ocr: str = "auto"  # auto | force | skip
    # auto | overlay | babeldoc: image-only pages are redrawn with Apple Vision or RapidOCR (overlay) or go the old BabelDOC route
    image_mode: Literal["auto", "overlay", "babeldoc"] = "auto"
    source_lang: str = (
        "auto"  # auto | en | ja: `translate()` resolves it to en or ja before any step; rebuild and append keep the existing language
    )
    pages: str | None = None
    toc: bool = True  # rebuild contents pages following the original page's columns (PDFs with a text layer only)
    figure_labels: bool = True  # OCR text in bitmap figures of text pages, redraw translated labels on them (needs an OCR engine)
    retouch: bool = True  # redraw headings BabelDOC shrank and restore reference lists from the source page (PDFs with a text layer only)
    ignore_cache: bool = False
    rebuild: bool = False  # rebuild from the translation memory (translations.json) and user edits; only missing paragraphs call the LLM
    replay_memory: bool = False  # internal to `rebuild`: the proxy answers with translations from the loaded memory
    bypass_cache: bool = (
        False  # internal: user edits exist, so the BabelDOC cache (blind to edits) is skipped and the translation memory replaces it
    )
    append: bool = False  # append the untranslated `pages` to the existing book translation in out_dir (see book.py)
    # with `append`: the already translated pages of `pages` are translated again in the same run. "reuse": the translation memory answers
    # first (near zero cost, the page is laid out again); "fresh": paragraphs found only on those pages are sent to the LLM again
    retranslate: Literal["reuse", "fresh"] | None = None
    # internal: a child run of `append` (or a per-page rebuild): extract terms for these pages and merge them into the book's table, without
    # consuming all pending term edits
    appending: bool = False
    book_glossary: Path | None = None  # internal: the book's current glossary; its rows win over new rows
    glossary_pages: str | None = None  # internal: pass 0 extracts terms only from these pages (None: `pages`)
    # internal: the caller splices the pages of this run into the book's PDF, so this run's PDF may leave the pages outside `pages` blank
    spliced: bool = False
    run: Run | None = None  # internal: the run in progress (runs.jsonl ledger, live cost, partial work); created by `translate`
    port: int = 8765
    timeout: int = 600
    extra_args: list[str] = field(default_factory=list)  # extra arguments passed straight to pdf2zh_next


@dataclass
class RunContext:
    """State of one `_run` call. The run's `llms`, `result`, `resume` and `pages` live on `run` (which lives for a whole CLI command) and
    are read through `run`, not copied here. The defaulted fields are filled in by the steps in `translate_steps` order."""

    run: Run
    pdf: Path
    name: str
    out_dir: Path
    run_log: Path
    settings: Settings
    opts: TranslateOptions
    progress: Progress
    source: Path  # PDF read by pass 0 and BabelDOC: the original, the OCRed copy, or the copy with the image engine's hidden text layer
    start: float = 0.0  # time.monotonic() when `_run` started (elapsed_s)
    started_at: float = 0.0  # time.time() when translation started: the map pass's IL file must be newer than this
    total_pages: int = 0
    selected: list[int] | None = None  # selected pages (0-based indexes); None is the whole document
    timing: dict[str, float] = field(default_factory=dict)
    map_rows: dict[str, list[dict]] = field(default_factory=dict)  # rows of contents pages and image pages for the paragraph map
    deskew: dict[int, float] = field(default_factory=dict)  # deskew angle per scanned page (1-based) recorded by OCR, for the paragraph map
    image_pages: list[int] = field(default_factory=list)
    lines: dict = field(default_factory=dict)
    text_pages: list[int] = field(default_factory=list)
    flags: list[str] = field(default_factory=list)  # extra pdf2zh_next arguments for the main pass and the map pass
    glossary: Path | None = None
    state: ProxyState | None = None
    memory: TranslationMemory | None = None
    user_terms: dict[str, tuple[str, str]] = field(default_factory=dict)  # glossary-user.csv
    use_memory: bool = False
    overrides: dict[str, str] = field(default_factory=dict)  # accepted hand edits (source_key -> translation), from overrides.json

    def finishing(self, message: str, done: float) -> None:
        """Progress of the work left once the text is translated (`TRANSLATED` percent of the translate stage): `done` goes from 0 to 1.
        The PDF is already in the output folder then, so a bar that stood at 100% looked like a hang."""
        self.progress.progress("translate", TRANSLATED + (100.0 - TRANSLATED) * min(max(done, 0.0), 1.0), message=message)

    def translated_pdfs(self, stem: str) -> list[Path]:
        """`<stem>.vi.mono.pdf` in the output folder, if it was written. Never a glob: other `.vi.*.pdf` files there are not this run's."""
        path = self.out_dir / f"{stem}.vi.mono.pdf"
        return [path] if path.is_file() else []

    @property
    def result(self) -> RunResult:
        """The run's `result` (`run.result`), created by `_run` before any step."""
        assert isinstance(self.run.result, RunResult)
        return self.run.result
