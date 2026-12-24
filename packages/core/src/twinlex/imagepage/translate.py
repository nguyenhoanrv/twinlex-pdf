"""Translate the text blocks of image pages with exactly the existing Vietnamese layer: glossary, system prompt, draft, review, gates.

No translation logic is rewritten: each page builds a request identical to the batch request BabelDOC sends (prompt, rules,
glossary, then `BATCH_MARKER` and a JSON array of `{id, input, layout_label}`), passed straight to `ProxyState.handle` in process,
not over HTTP. That way the review pass and the number, placeholder and length gates run exactly as on the old path.

The cache `imagepage-cache.json` (in the output folder) is keyed by model, prompt version, glossary and the page's source text:
re-translating after tweaking the drawing does not call the LLM.
"""

import csv
import hashlib
import json
import re
import threading
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

from .. import resource_path
from ..cjk import has_cjk, strip_cjk_spaces
from ..events import cancel_requested
from ..llm import stops_run
from ..review import BATCH_MARKER, ProxyState, parse_json_array
from ..source_lang import system_prompt
from .layout import Block

PROMPT_VERSION = "1"
MAX_BLOCKS_PER_REQUEST = 40  # longer pages are split, as BabelDOC splits by a token threshold
MAX_CHARS_PER_REQUEST = 6000

STRUCTURE_RULES = """Follow all rules strictly.

## Structure Rules
1. Keep **the same number of paragraphs as the input**.
2. Treat each input paragraph **as an independent, fixed unit**.
   → Do NOT merge paragraphs, split paragraphs, or move content between paragraphs.
3. Inside each paragraph, you may adjust word order for fluency, but:
   - Do NOT change the meaning.
   - Do NOT move placeholders, tags, or code outside their paragraph.
4. Translate ALL human-readable content into vi.

## Do NOT Modify
- Tags (e.g., <style>, <b>, <code>): keep them exactly the same.
  *Translate tag-internal text except code blocks (<code>…</code>)*.
- Placeholders: `{v1}`, `{name}`, `%s`, `%d`, `[[...]]`, `%%...%%` — keep exactly unchanged.
- JSON keys or structure.

## Glossary
If a glossary is provided:
- Always use the exact target term.
- Apply glossary items even inside tags or when broken by hyphens/line breaks.
- If glossary does NOT include a term, translate it naturally.

## Output Format
Return a JSON array of the same length.
For each item:
- Keep the same "id" and remove other fields like "input" and "layout_label".
- Add "output" with the translated text only.
- No extra text, no ```json blocks.

## Style
- Produce fluent, professional vi.
- Preserve punctuation unless needed for target language fluency.

### Example
Input:
[
    {
    "id": 0,
    "input": "Run tests <b>now</b>",
    "layout_label": "button"
    }
]
Output:
[
    {
    "id": 0,
    "output": "Chạy test <b>ngay</b>"
    }
]
"""

LABELS = {"text": "plain text"}


@dataclass
class PageResult:
    outputs: dict[int, str]  # block id -> translation (may contain <b> tags)
    unchanged: list[int] = field(default_factory=list)  # blocks still identical to the source: the reviewer checks if they are proper names
    missing: list[int] = field(default_factory=list)  # blocks the model did not return, kept verbatim
    cached: bool = False


def load_glossary(path: Path | None) -> list[tuple[str, str]]:
    if path is None or not Path(path).is_file():
        return []
    with open(path, encoding="utf-8", newline="") as f:
        return [(row["source"].strip(), row["target"].strip()) for row in csv.DictReader(f) if row.get("source") and row.get("target")]


def glossary_hash(entries: list[tuple[str, str]]) -> str:
    return hashlib.sha256(json.dumps(sorted(entries), ensure_ascii=False).encode()).hexdigest()[:16]


def relevant_terms(entries: list[tuple[str, str]], text: str) -> list[tuple[str, str]]:
    """Glossary entries that appear in the page text (as BabelDOC only puts relevant entries into the prompt).

    Terms with CJK characters match as substrings (Japanese has no word boundaries: 機械学習 is inside 機械学習の手法); Latin terms keep
    word boundaries."""
    text = strip_cjk_spaces(text)
    found = []
    for src, tgt in entries:
        if has_cjk(src):
            hit = strip_cjk_spaces(src).lower() in text.lower()
        else:
            hit = re.search(rf"(?<!\w){re.escape(src)}(?!\w)", text, re.I) is not None
        if hit:
            found.append((src, tgt))
    return found


def build_request(blocks: list[Block], terms: list[tuple[str, str]], hints: list[str], source_lang: str = "en") -> str:
    """A batch request with the same structure as BabelDOC's, so `ProxyState.handle` recognises and reviews it."""
    system = system_prompt(source_lang).strip()
    extra = resource_path("prompts", "image-page-vi.txt").read_text(encoding="utf-8").strip()
    parts = [system, extra, STRUCTURE_RULES]
    if hints:
        parts.append("## Contextual Hints for Better Translation\n" + "\n".join(f"{n}. {h}" for n, h in enumerate(hints, 1)))
    if terms:
        rows = "\n".join(f"| {s} | {t} |" for s, t in terms)
        parts.append(f"## Glossary Tables\n\n### Glossary: ai-vi\n\n| Source Term | Target Term |\n|-------------|-------------|\n{rows}")
    items = [{"id": b.id, "input": b.marked, "layout_label": LABELS.get(b.label, b.label)} for b in blocks]
    parts.append(f"{BATCH_MARKER}\n\n{json.dumps(items, ensure_ascii=False, indent=2)}")
    return "\n\n".join(parts)


def chunk_blocks(blocks: list[Block]) -> list[list[Block]]:
    chunks, current, chars = [], [], 0
    for b in blocks:
        if current and (len(current) >= MAX_BLOCKS_PER_REQUEST or chars + len(b.marked) > MAX_CHARS_PER_REQUEST):
            chunks.append(current)
            current, chars = [], 0
        current.append(b)
        chars += len(b.marked)
    if current:
        chunks.append(current)
    return chunks


def _strip_tags(text: str) -> str:
    return re.sub(r"</?b>", "", text)


class PageTranslator:
    """Translates the blocks of each image page through `ProxyState` (draft, review, gates) with an on-disk cache."""

    def __init__(  # noqa: PLR0913 - keyword interface that the pipeline and the tests call
        self,
        state: ProxyState,
        glossary: Path | None,
        cache_path: Path | None = None,
        ignore_cache: bool = False,
        parallel: int = 4,
        log: Callable = print,
        source_lang: str = "en",
    ):
        self.state = state
        self.source_lang = source_lang
        self.entries = load_glossary(glossary)
        self.glossary_key = glossary_hash(self.entries)
        self.cache_path = cache_path
        self.ignore_cache = ignore_cache
        self.parallel = max(1, parallel)
        self.log = log
        self._lock = threading.Lock()
        self._cache: dict = {}
        if cache_path and cache_path.is_file() and not ignore_cache:
            try:
                data = json.loads(cache_path.read_text(encoding="utf-8"))
                self._cache = data.get("entries", {}) if data.get("version") == PROMPT_VERSION else {}
            except (OSError, ValueError):
                self._cache = {}

    def _key(self, blocks: list[Block], hint: str | None = None) -> str:
        payload = [
            PROMPT_VERSION,
            self.state.llm.model,
            self.state.review_llm.model if self.state.review else None,
            self.glossary_key,
            [(b.id, b.label, b.marked) for b in blocks],
        ]
        if self.source_lang != "en":
            payload.append(self.source_lang)  # the English key is unchanged: old caches still hit
        if hint:
            payload.append(hint)  # figure labels: a changed context sentence re-translates; image pages (no hint) keep the old key
        return hashlib.sha256(json.dumps(payload, ensure_ascii=False).encode()).hexdigest()

    def _save(self) -> None:
        if not self.cache_path:
            return
        tmp = self.cache_path.with_suffix(".tmp")
        tmp.write_text(json.dumps({"version": PROMPT_VERSION, "entries": self._cache}, ensure_ascii=False), encoding="utf-8")
        tmp.replace(self.cache_path)

    def _ask(self, blocks: list[Block], hints: list[str]) -> dict[int, str]:
        page_text = " ".join(b.text for b in blocks)
        request = build_request(blocks, relevant_terms(self.entries, page_text), hints, self.source_lang)
        code, payload = self.state.handle({"messages": [{"role": "user", "content": request}], "temperature": 0.0})
        if self.state.stop_error is not None and code != 200:
            raise self.state.stop_error
        if code != 200:
            raise RuntimeError(payload.get("error", {}).get("message", f"nhà cung cấp trả mã {code}"))
        items = parse_json_array(payload["choices"][0]["message"]["content"]) or []
        return {
            int(it["id"]): str(it.get("output", "")).strip()
            for it in items
            if isinstance(it, dict) and "id" in it and str(it["id"]).lstrip("-").isdigit()
        }

    def translate_page(self, index: int, total: int, blocks: list[Block], hint: str | None = None) -> PageResult:
        """Translate every `translate` block of one page. A provider error raises RuntimeError naming the page (never leaves a blank page).

        `hint` replaces the default context sentence (image page or slide), e.g. for figure labels on a page that has a text layer."""
        if cancel_requested.is_set():
            raise KeyboardInterrupt
        todo = [b for b in blocks if b.translate]
        if not todo:
            return PageResult({})
        key = self._key(todo, hint)
        with self._lock:
            hit = self._cache.get(key)
        if hit is not None:
            outputs = {int(k): v for k, v in hit["outputs"].items()}
            return self._finish(todo, outputs, cached=True)
        title = next((b.text for b in todo if b.label == "title"), None)
        hints = [
            hint
            or f"This is page {index + 1} of {total} of a document made of images (a slide or a scanned page); each item is one text block "
            f"of that page, in reading order."
        ]
        if title:
            hints.append(f"Title of this page: {title}")
        outputs: dict[int, str] = {}
        try:
            for chunk in chunk_blocks(todo):
                if cancel_requested.is_set():
                    raise KeyboardInterrupt
                outputs.update(self._ask(chunk, hints))
                missing = [b for b in chunk if not outputs.get(b.id)]
                if missing and cancel_requested.is_set():
                    raise KeyboardInterrupt
                if missing:  # one retry for just the missing blocks
                    outputs.update({k: v for k, v in self._ask(missing, hints).items() if v})
        except KeyboardInterrupt:
            raise
        except Exception as e:  # noqa: BLE001
            if stops_run(e):
                raise
            raise RuntimeError(f"không dịch được trang {index + 1}: {e}") from e
        result = self._finish(todo, outputs, cached=False)
        if not result.missing:
            with self._lock:
                self._cache[key] = {"outputs": {str(k): v for k, v in result.outputs.items()}}
                self._save()
        return result

    def _finish(self, todo: list[Block], outputs: dict[int, str], cached: bool) -> PageResult:
        final: dict[int, str] = {}
        missing, unchanged = [], []
        for b in todo:
            out = outputs.get(b.id, "")
            if not _strip_tags(out).strip():  # empty or only tags: treat as not returned, keep the source instead of erasing it
                missing.append(b.id)
                final[b.id] = b.marked  # never leave a block empty: keep it verbatim
                continue
            final[b.id] = out
            if _strip_tags(out).strip().casefold() == b.text.strip().casefold():
                unchanged.append(b.id)
        return PageResult(final, unchanged, missing, cached)

    def translate_pages(
        self, pages: dict[int, list[Block]], total: int, progress: Callable[[int, int], None] | None = None
    ) -> dict[int, PageResult]:
        """Translate pages in parallel (`parallel` pages at a time). Returns {page index: result}."""
        results: dict[int, PageResult] = {}
        done = 0
        pool = ThreadPoolExecutor(max_workers=min(self.parallel, max(1, len(pages))))
        futures = {i: pool.submit(self.translate_page, i, total, blocks) for i, blocks in pages.items()}
        try:
            for i, fut in futures.items():
                results[i] = fut.result()
                done += 1
                if progress:
                    progress(done, len(pages))
        finally:
            pool.shutdown(wait=False, cancel_futures=True)
        return results
