"""Reading assistant: `twinlex assist --stdio`, a long-running process that receives questions and streams Vietnamese answers.

JSONL contract (one JSON per line):
  stdin:  {"id", "type": "ask", "mode": "explain|chat", "model", "out_dir", "selection", "paragraph_id", "side": "src|dst",
           "messages": [{"role", "content"}], "scope": "passage|book", "pdf"}
          {"id", "type": "cancel"}
  stdout: {"type": "ready", "version"}
          {"type": "error", "message"}   (an error not tied to a question: broken line, no id)
          {"id", "event": <AG-UI event>}   one event of the question `id`, built with `ag-ui-protocol` (camelCase keys)
A question is one AG-UI run: RUN_STARTED (threadId = hash of out_dir, runId = id), TEXT_MESSAGE_START, TEXT_MESSAGE_CONTENT
(`delta`)..., TEXT_MESSAGE_END, then RUN_FINISHED (`result.usage`: prompt_tokens, completion_tokens, cost_usd, billing) or RUN_ERROR
(`message`, `code`). Only RUN_FINISHED and RUN_ERROR end a question. RUN_ERROR codes: `cancelled` (stopped after `cancel`), `bad_request`,
`busy`, `timeout`, `llm`, `book_index`, `internal`; the app adds `interrupted` when the process stops under a question.

A chat question with `scope: "book"` (and `pdf`, the original PDF the app filled in) is answered from the whole book. After RUN_STARTED
comes TOOL_CALL_START of the core-side tool `search_book`; when the book's index has to be built or extended, STEP_STARTED "index",
ACTIVITY_SNAPSHOT `book_index` ({stage, done, total}, at least every `book_index.HEARTBEAT_S` seconds, outside the per-question timeout)
and STEP_FINISHED "index"; then STEP_STARTED/FINISHED "rewrite" around one short LLM call that turns the question (and the previous one)
into a query and keywords in the book's language (no book text is sent); then TOOL_CALL_ARGS ({query, keywords}), TOOL_CALL_END,
TOOL_CALL_RESULT (JSON: the excerpts found, numbered from 1, with a short extract each) and the answer as above. The search runs again
on every question, and only the excerpts found for this question are sent to the LLM.

Human-readable logs go to stderr. The process exits when stdin closes or when writing stdout raises BrokenPipe, so it is not
orphaned when the app dies.

Text taken from the document (paragraph, selection, summary, terms, book excerpts, quotes in the history of a book question) is
wrapped in delimiters carrying a random code, and the prompt states clearly that it is data, not instructions.
"""

import asyncio
import csv
import hashlib
import json
import os
import re
import secrets
import signal
import sys
import threading
from dataclasses import dataclass
from pathlib import Path

from ag_ui.core import (
    ActivitySnapshotEvent,
    BaseEvent,
    RunErrorEvent,
    RunFinishedEvent,
    RunStartedEvent,
    StepFinishedEvent,
    StepStartedEvent,
    TextMessageContentEvent,
    TextMessageEndEvent,
    TextMessageStartEvent,
    ToolCallArgsEvent,
    ToolCallEndEvent,
    ToolCallResultEvent,
    ToolCallStartEvent,
)

from . import __version__, parmap, resource_path
from .book_index import Attached, BookIndex, BookIndexError, BookIndexes, attach_paragraphs, book_state
from .cjk import strip_cjk_spaces
from .config import DEFAULT_MODEL, current_model, ensure_provider_key, load_env_file, redact
from .contracts.assist_request import AskRequest, ChatMessage
from .contracts_io import field_valid, valid
from .embed_model import Cancelled as IndexCancelled, EmbedModelError
from .llm import LLM, LLMError, stops_run
from .source_lang import DEFAULT as DEFAULT_SOURCE, NAMES as SOURCE_NAMES

MAX_LINE = 4 * 1024 * 1024
MAX_SELECTION = 4000
MAX_PARAGRAPH = 6000
MAX_MESSAGES = 20
MAX_MESSAGE_CHARS = 8000
MAX_CONCURRENT = 8
MAX_GLOSSARY_TERMS = 30
REQUEST_TIMEOUT = 300.0

# RUN_ERROR codes (`interrupted` is only written by the app, when the process stops under a question)
CANCELLED = "cancelled"
BAD_REQUEST = "bad_request"
BUSY = "busy"
TIMEOUT = "timeout"
LLM_FAILED = "llm"
INDEX_FAILED = "book_index"
INTERNAL = "internal"

# Whole-book questions
PASSAGE, BOOK = "passage", "book"
SEARCH_TOOL = "search_book"
INDEX_ACTIVITY = "book_index"
LOW_MATCH_K = 4  # excerpts sent when even the best match is below the threshold
MAX_EXCERPT = 240  # characters of an excerpt shown in the app's search card (the LLM gets the whole chunk)
MAX_QUESTION = 2000  # characters of one question sent to the rewrite call
MAX_QUERY = 500
MAX_KEYWORDS = 8
MAX_KEYWORD = 80
REWRITE_TIMEOUT = 45.0
REWRITE_MAX_TOKENS = 400
PROGRESS_GAP_S = 1.0  # at most one progress snapshot per this many seconds (the build reports every batch)
NOT_FOUND = "Không tìm thấy nội dung này trong sách."
LOW_MATCH_NOTE = (
    "\n\nLưu ý: lần tìm này khớp yếu, rất có thể các đoạn dưới đây không chứa câu trả lời. Nếu vậy, trả lời đúng một câu "
    f'"{NOT_FOUND}" và không đoán.'
)
BOOK_LANGUAGES = {"en": "English", "ja": "Japanese"}
QUOTE_RE = re.compile(r'\ATrích đoạn: "(.*?)"\n\n', re.DOTALL)  # the quote the app puts before a question (state/chat.ts)
JSON_OBJECT_RE = re.compile(r"\{.*\}", re.DOTALL)


class BadRequest(ValueError):
    pass


def run_line(rid: str, event: BaseEvent) -> dict:
    """The stdout envelope of one AG-UI event of the question `rid` (keys serialized the way the package does: camelCase, absent
    optional fields left out)."""
    return {"id": rid, "event": event.model_dump(mode="json", by_alias=True)}


def run_error(rid: str, message: str, code: str) -> dict:
    return run_line(rid, RunErrorEvent(message=message, code=code))


def thread_id_of(out_dir: object) -> str:
    """AG-UI threadId of a question: a short hash of its translation directory (the conversation is per document), never the path
    itself."""
    raw = out_dir if isinstance(out_dir, str) else ""
    return hashlib.sha256(raw.encode("utf-8", "surrogatepass")).hexdigest()[:16]


def fence(text: str, nonce: str) -> str:
    """Wrap `text` in delimiters carrying the code `nonce`. Text in the document cannot guess the code, so it cannot close the
    delimiter."""
    text = text.replace("<<<", "‹‹‹").replace(">>>", "›››")  # do not let document text fake a delimiter
    return f"<<<DU_LIEU:{nonce}>>>\n{text}\n<<<HET_DU_LIEU:{nonce}>>>"


def clip(text: str, limit: int) -> str:
    text = text.strip()
    return text if len(text) <= limit else text[:limit].rstrip() + " […]"


JA_NOTE = "\n\nBản gốc là tiếng Nhật: tên người viết theo romaji; khi nhắc một thuật ngữ tiếng Nhật thì kèm chữ gốc trong ngoặc ở lần đầu."


def source_lang_of(out_dir: Path) -> str:
    """Source language of the translation in `out_dir` (`result.json`; a missing file or key means English)."""
    try:
        lang = json.loads((out_dir / "result.json").read_text(encoding="utf-8")).get("source_lang")
    except (OSError, ValueError, AttributeError):
        return DEFAULT_SOURCE
    return lang if lang in SOURCE_NAMES else DEFAULT_SOURCE


def glossary_terms(out_dir: Path, text: str) -> tuple[list[tuple[str, str]], dict]:
    """(glossary terms that appear in `text`, the pass-0 report). A missing file just drops that part, without an error."""
    try:
        result = json.loads((out_dir / "result.json").read_text(encoding="utf-8"))
        csv_path = Path(result["glossary"])
    except (OSError, ValueError, KeyError, TypeError):
        return [], {}
    terms: list[tuple[str, str]] = []
    lowered = strip_cjk_spaces(text).lower()  # Japanese text selected in pdf.js may still have spaces at line breaks
    try:
        with open(csv_path, encoding="utf-8", newline="") as f:
            for row in csv.DictReader(f):
                src, tgt = (row.get("source") or "").strip(), (row.get("target") or "").strip()
                if src and tgt and strip_cjk_spaces(src).lower() in lowered:
                    terms.append((src, tgt))
    except OSError:
        pass
    try:
        report = json.loads(csv_path.with_suffix(".report.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        report = {}
    return sorted(set(terms))[:MAX_GLOSSARY_TERMS], report if isinstance(report, dict) else {}


_MAP_CACHE: dict[str, tuple[tuple[int, int], dict | None]] = {}


def cached_map(out_dir: Path) -> dict | None:
    """`parmap.read_map` memoized by (mtime, size): repeated questions about the same document do not re-read a large file every
    time."""
    path = out_dir / parmap.FILE_NAME
    try:
        st = path.stat()
    except OSError:
        return None
    stamp = (st.st_mtime_ns, st.st_size)
    hit = _MAP_CACHE.get(str(path))
    if hit and hit[0] == stamp:
        return hit[1]
    data = parmap.read_map(out_dir)
    if len(_MAP_CACHE) > 8:
        _MAP_CACHE.clear()
    _MAP_CACHE[str(path)] = (stamp, data)
    return data


def document_parts(data: dict | None, report: dict, nonce: str) -> list[str]:
    """The document's name and its field and summary (pass 0), each fenced."""
    parts = []
    name = (data or {}).get("source_pdf")
    if name:
        parts.append(f"Tên tài liệu:\n{fence(str(name), nonce)}")
    if report.get("domain") or report.get("summary"):
        parts.append(
            "Ngành và tóm tắt tài liệu:\n"
            f"{fence(clip(' — '.join(filter(None, [str(report.get('domain') or ''), str(report.get('summary') or '')])), 1500), nonce)}"
        )
    return parts


def terms_part(terms: list[tuple[str, str]], nonce: str, label: str) -> list[str]:
    return [f"{label} (gốc → dịch):\n" + fence("\n".join(f"{s} → {t}" for s, t in terms), nonce)] if terms else []


def build_context(out_dir: Path, paragraph_id: str | None, selection: str, nonce: str) -> str:
    """Context block sent with the question: document name, summary and field, source paragraph and its translation, terms in the
    paragraph. The full text is never sent."""
    data = cached_map(out_dir)
    paragraph = next((p for p in (data or {}).get("paragraphs", []) if p.get("id") == paragraph_id), None) if paragraph_id else None
    text_for_terms = " ".join(
        filter(None, [selection, paragraph and paragraph.get("src_text", ""), paragraph and paragraph.get("dst_text", "")])
    )
    terms, report = glossary_terms(out_dir, text_for_terms)
    parts = document_parts(data, report, nonce)
    if paragraph:
        parts.append(
            f"Đoạn đang xem, bản gốc {SOURCE_NAMES[source_lang_of(out_dir)]}:\n"
            f"{fence(clip(str(paragraph.get('src_text', '')), MAX_PARAGRAPH), nonce)}"
        )
        parts.append(f"Đoạn đang xem, bản dịch tiếng Việt:\n{fence(clip(str(paragraph.get('dst_text', '')), MAX_PARAGRAPH), nonce)}")
    parts += terms_part(terms, nonce, "Thuật ngữ trong đoạn")
    return "\n\n".join(parts)


@dataclass(frozen=True)
class Ask:
    """A validated `ask` request."""

    mode: str
    out_dir: Path
    selection: str
    paragraph_id: str | None
    side: object
    history: list[dict]  # user/assistant messages, non-empty, cut to MAX_MESSAGES
    scope: str
    pdf: Path | None  # the book's original PDF (scope book only)


def parse_ask(req: dict) -> Ask:
    """Check a request key by key against the type in `AskRequest` (the whole line is not validated with the model): unknown keys are
    ignored, missing keys get defaults, and every error has its own message. Raises BadRequest."""
    mode = req.get("mode")
    if not isinstance(mode, str) or not field_valid(AskRequest, "mode", mode):
        raise BadRequest("mode phải là explain hoặc chat")
    out_dir = req.get("out_dir")
    if not field_valid(AskRequest, "out_dir", out_dir) or not out_dir or not Path(out_dir).is_dir():
        raise BadRequest("thư mục bản dịch không tồn tại")
    selection = req.get("selection") or ""
    if not field_valid(AskRequest, "selection", selection):
        raise BadRequest("selection phải là chuỗi")
    paragraph_id = req.get("paragraph_id")
    if not field_valid(AskRequest, "paragraph_id", paragraph_id):
        raise BadRequest("paragraph_id phải là chuỗi")
    scope = req.get("scope") or PASSAGE
    if not field_valid(AskRequest, "scope", scope):
        raise BadRequest("scope phải là passage hoặc book")
    pdf = req.get("pdf")
    if scope == BOOK:
        if mode != "chat":
            raise BadRequest("hỏi cả sách chỉ dùng cho chat")
        if not isinstance(pdf, str) or not pdf or not Path(pdf).is_absolute():
            raise BadRequest("hỏi cả sách cần đường dẫn PDF gốc của sách")
    history = req.get("messages") or []
    if not isinstance(history, list) or len(history) > 200:
        raise BadRequest("messages không hợp lệ")
    clean: list[dict] = []
    for m in history:
        if not valid(ChatMessage, m):
            raise BadRequest("mỗi message cần role user hoặc assistant và content là chuỗi")
        if m["content"].strip():
            clean.append({"role": m["role"], "content": m["content"][:MAX_MESSAGE_CHARS]})
    clean = clean[-MAX_MESSAGES:]
    if mode == "explain" and not selection.strip():
        raise BadRequest("Explain cần selection")
    if mode == "chat" and (not clean or clean[-1]["role"] != "user"):
        raise BadRequest("chat cần message cuối của người dùng")
    return Ask(
        mode,
        Path(out_dir),
        selection,
        paragraph_id,
        req.get("side"),
        clean,
        scope,
        Path(pdf) if scope == BOOK and isinstance(pdf, str) else None,
    )


def system_prompt(name: str, out_dir: Path) -> str:
    lang = source_lang_of(out_dir)
    system = resource_path("prompts", name).read_text(encoding="utf-8").strip().replace("{source_name}", SOURCE_NAMES[lang])
    return system + JA_NOTE if lang == "ja" else system


def passage_messages(ask: Ask) -> list[dict]:
    """Messages of a question about the open passage."""
    nonce = secrets.token_hex(6)
    system = system_prompt(f"{ask.mode}-vi.txt", ask.out_dir)
    context = build_context(ask.out_dir, ask.paragraph_id, ask.selection, nonce)
    if ask.selection.strip():
        context += (
            f"\n\nPhần người đọc đang chọn ({'bản gốc' if ask.side == 'src' else 'bản dịch'}):\n"
            f"{fence(clip(ask.selection, MAX_SELECTION), nonce)}"
        )
    system = f"{system}\n\nNgữ cảnh (dấu phân cách có mã {nonce}):\n\n{context.strip()}"
    if ask.mode == "explain":
        return [{"role": "system", "content": system}, {"role": "user", "content": "Giải thích phần tôi đang chọn."}]
    return [{"role": "system", "content": system}, *ask.history]


def build_messages(req: dict) -> list[dict]:
    """The message list sent to the LLM for a question about the open passage. Raises BadRequest when the request is invalid."""
    return passage_messages(parse_ask(req))


# ---- whole-book questions


def split_quote(content: str) -> tuple[str | None, str]:
    """(quote the app put before a question, the question itself)."""
    m = QUOTE_RE.match(content)
    return (m.group(1), content[m.end() :]) if m else (None, content)


def fenced_history(history: list[dict], nonce: str) -> list[dict]:
    """The history of a book question: a quote taken from the book before a user message goes inside the delimiters."""
    out = []
    for m in history:
        quote, rest = split_quote(m["content"]) if m["role"] == "user" else (None, m["content"])
        out.append({"role": m["role"], "content": f"Trích đoạn:\n{fence(quote, nonce)}\n\n{rest}" if quote is not None else m["content"]})
    return out


def questions_of(history: list[dict]) -> tuple[str, str | None]:
    """(the current question, the previous question if any), without the quotes."""
    asked = [split_quote(m["content"])[1].strip() for m in history if m["role"] == "user"]
    return asked[-1][:MAX_QUESTION], (asked[-2][:MAX_QUESTION] if len(asked) > 1 else None)


def rewrite_messages(question: str, previous: str | None, lang: str) -> list[dict]:
    """The rewrite call: only the reader's questions, never text of the book."""
    system = resource_path("prompts", "book-query.txt").read_text(encoding="utf-8").strip().replace("{book_language}", BOOK_LANGUAGES[lang])
    user = (f"Previous question: {previous}\n" if previous else "") + f"Question: {question}"
    return [{"role": "system", "content": system}, {"role": "user", "content": user}]


def parse_rewrite(text: str) -> tuple[str, list[str]] | None:
    """(query, keywords) from the rewrite answer, or None when it is not the JSON object asked for."""
    m = JSON_OBJECT_RE.search(text or "")
    if not m:
        return None
    try:
        data = json.loads(m.group(0))
    except ValueError:
        return None
    query = data.get("query") if isinstance(data, dict) else None
    if not isinstance(query, str) or not query.strip():
        return None
    raw = data.get("keywords")
    keywords = [k.strip()[:MAX_KEYWORD] for k in raw if isinstance(k, str) and k.strip()] if isinstance(raw, list) else []
    return " ".join(query.split())[:MAX_QUERY], keywords[:MAX_KEYWORDS]


def fallback_query(question: str, previous: str | None) -> str:
    """The query when the rewrite fails: the question itself, joined to the previous one."""
    return f"{previous} {question}" if previous else question


@dataclass(frozen=True)
class BookSearch:
    passages: list[Attached]  # numbered from 1 in this order
    below_threshold: bool
    top_cosine: float


def search_passages(index: BookIndex, out_dir: Path, query: str, keywords: list[str]) -> BookSearch:
    """The excerpts of one book question: the index's hybrid search (TOP_K, at most PER_PAGE per page) joined to the translated
    paragraphs. When even the best match is below the threshold only the LOW_MATCH_K best excerpts are kept."""
    found = index.search(query, keywords)
    hits = found.hits[:LOW_MATCH_K] if found.below_threshold else found.hits
    return BookSearch(attach_paragraphs(hits, out_dir, book_state(out_dir)), found.below_threshold, found.top_cosine)


def tool_result(search: BookSearch, skipped_pages: int) -> dict:
    """The `search_book` result shown by the app: where each excerpt is, with a short extract (never sent back to the LLM)."""
    passages = []
    for n, a in enumerate(search.passages, 1):
        item: dict = {"n": n, "page": a.hit.chunk.page, "translated": a.translated, "box": list(a.hit.chunk.box)}
        if a.paragraph_id:
            item["paragraph_id"] = a.paragraph_id
        item["excerpt"] = clip(a.hit.chunk.text, MAX_EXCERPT)
        passages.append(item)
    return {"passages": passages, "skipped_pages": skipped_pages, "below_threshold": search.below_threshold}


def book_messages(ask: Ask, search: BookSearch) -> list[dict]:
    """Messages of a whole-book question: exactly this question's excerpts (each one and its translation fenced), the document's name
    and summary, the terms found in the excerpts, the history with its quotes fenced."""
    nonce = secrets.token_hex(6)
    lang = source_lang_of(ask.out_dir)
    system = system_prompt("book-vi.txt", ask.out_dir)
    if search.below_threshold:
        system += LOW_MATCH_NOTE
    texts = [a.hit.chunk.text for a in search.passages] + [a.dst_text or "" for a in search.passages]
    terms, report = glossary_terms(ask.out_dir, " ".join(texts))
    parts = document_parts(cached_map(ask.out_dir), report, nonce)
    for n, a in enumerate(search.passages, 1):
        state = "đã dịch" if a.translated else "chưa dịch"
        source = fence(clip(a.hit.chunk.text, MAX_PARAGRAPH), nonce)
        block = f"[{n}] Trang {a.hit.chunk.page} ({state}), bản gốc {SOURCE_NAMES[lang]}:\n{source}"
        if a.dst_text:
            block += f"\nBản dịch tiếng Việt của đoạn tương ứng:\n{fence(clip(a.dst_text, MAX_PARAGRAPH), nonce)}"
        parts.append(block)
    parts += terms_part(terms, nonce, "Thuật ngữ trong các đoạn")
    if ask.selection.strip():
        parts.append(f"Phần người đọc đang chọn:\n{fence(clip(ask.selection, MAX_SELECTION), nonce)}")
    system = f"{system}\n\nCác đoạn tìm được trong sách và ngữ cảnh (dấu phân cách có mã {nonce}):\n\n" + "\n\n".join(parts)
    return [{"role": "system", "content": system}, *fenced_history(ask.history, nonce)]


def add_usage(a: dict | None, b: dict | None) -> dict | None:
    """Usage of two calls of one question; the cost is unknown when either one's is."""
    if a is None or b is None:
        return a or b
    cost = None if a.get("cost_usd") is None or b.get("cost_usd") is None else round(a["cost_usd"] + b["cost_usd"], 6)
    return {
        "prompt_tokens": a.get("prompt_tokens", 0) + b.get("prompt_tokens", 0),
        "completion_tokens": a.get("completion_tokens", 0) + b.get("completion_tokens", 0),
        "cost_usd": cost,
        "billing": "plan" if "plan" in (a.get("billing"), b.get("billing")) else "api",
    }


def model_of(req: dict) -> str:
    """The request's model, then TWINLEX_MODEL from the env file, then the default model: same order as the translation pass."""
    model = req.get("model") or os.environ.get("TWINLEX_MODEL") or DEFAULT_MODEL
    if not isinstance(model, str) or not model.strip() or len(model) > 200:
        raise BadRequest("model không hợp lệ")
    return model.strip()


class Assistant:
    def __init__(self, emit, env_file: Path | None = None, api_base: str | None = None, indexes: BookIndexes | None = None):
        self.emit = emit
        self.api_base = api_base
        if env_file is not None:
            load_env_file(env_file)
        self.llms: dict[str, LLM] = {}
        self.tasks: dict[str, asyncio.Task] = {}
        self.indexes = indexes or BookIndexes()

    def llm_for(self, model: str) -> LLM:
        api_base = self.api_base or os.environ.get("TWINLEX_API_BASE") or None
        model = current_model(model, api_base)
        ensure_provider_key(model, api_base)  # a missing key or sign-in is reported per request, the process stays alive
        if model not in self.llms:
            self.llms[model] = LLM(model, qps=float(os.environ.get("TWINLEX_QPS", "8")), api_base=api_base)
        return self.llms[model]

    async def book_index(self, rid: str, ask: Ask) -> BookIndex:
        """The book's index, built or extended when needed. While that runs, progress snapshots go out at most every PROGRESS_GAP_S
        seconds and at least every HEARTBEAT_S seconds (the index cache repeats the last one), inside an "index" step."""
        assert ask.pdf is not None  # parse_ask requires it for book questions
        activity = f"{rid}.index"
        latest: tuple[str, int, int] = ("start", 0, 0)
        wake = asyncio.Event()
        started = False

        def on_progress(stage: str, done: int, total: int) -> None:
            nonlocal latest
            latest = (stage, done, total)
            wake.set()

        def snapshot() -> dict:
            stage, done, total = latest
            content = {"stage": stage, "done": done, "total": total}
            return run_line(rid, ActivitySnapshotEvent(message_id=activity, activity_type=INDEX_ACTIVITY, content=content, replace=True))

        async def report() -> None:
            nonlocal started
            while True:
                await wake.wait()
                wake.clear()
                if not started:
                    started = True
                    await self.emit(run_line(rid, StepStartedEvent(step_name="index")))
                await self.emit(snapshot())
                await asyncio.sleep(PROGRESS_GAP_S)

        reporter = asyncio.create_task(report())
        try:
            index = await self.indexes.get(ask.pdf, ask.out_dir, on_progress)
        finally:
            reporter.cancel()
            await asyncio.gather(reporter, return_exceptions=True)
        if started:
            latest = ("done", latest[2], latest[2])
            await self.emit(snapshot())
            await self.emit(run_line(rid, StepFinishedEvent(step_name="index")))
        return index

    async def rewrite(self, rid: str, ask: Ask, llm: LLM) -> tuple[str, list[str], dict | None]:
        """(query, keywords, usage) of the rewrite call; on an error, a timeout or an unusable answer, the question itself."""
        question, previous = questions_of(ask.history)
        await self.emit(run_line(rid, StepStartedEvent(step_name="rewrite")))
        text, usage = "", None
        try:
            async with asyncio.timeout(REWRITE_TIMEOUT):
                async for part in llm.astream(
                    rewrite_messages(question, previous, source_lang_of(ask.out_dir)), temperature=0.0, max_tokens=REWRITE_MAX_TOKENS
                ):
                    if "delta" in part:
                        text = (text + part["delta"])[: REWRITE_MAX_TOKENS * 16]
                    else:
                        usage = part["usage"]
        except (LLMError, RuntimeError, TimeoutError) as e:
            if stops_run(e):  # the answer call would fail the same way
                raise
            print(f"assist: viết lại câu hỏi lỗi, tìm bằng câu hỏi gốc: {redact(str(e))}", file=sys.stderr)
        await self.emit(run_line(rid, StepFinishedEvent(step_name="rewrite")))
        parsed = parse_rewrite(text)
        if parsed is None:
            return fallback_query(question, previous), [], usage
        return parsed[0], parsed[1], usage

    async def search_book(self, rid: str, ask: Ask, llm: LLM, index: BookIndex) -> tuple[BookSearch, dict | None]:
        """The rest of the `search_book` tool call opened before the index step: rewrite the question, send the query as the call's
        arguments, search, send the result. Returns the search and the rewrite call's usage."""
        tool_id = f"{rid}.search"
        query, keywords, usage = "", [], None
        if index.chunks:
            query, keywords, usage = await self.rewrite(rid, ask, llm)
        args = json.dumps({"query": query, "keywords": keywords}, ensure_ascii=False)
        await self.emit(run_line(rid, ToolCallArgsEvent(tool_call_id=tool_id, delta=args)))
        await self.emit(run_line(rid, ToolCallEndEvent(tool_call_id=tool_id)))
        if index.chunks:
            search = await asyncio.to_thread(search_passages, index, ask.out_dir, query, keywords)
        else:
            search = BookSearch([], True, 0.0)
        result = json.dumps(tool_result(search, len(index.meta.get("skipped_pages") or [])), ensure_ascii=False)
        await self.emit(
            run_line(rid, ToolCallResultEvent(message_id=f"{rid}.search-result", tool_call_id=tool_id, content=result, role="tool"))
        )
        return search, usage

    async def answer_book(self, rid: str, ask: Ask, llm: LLM, open_text, message_id: str) -> dict | None:
        """A whole-book answer: the `search_book` tool call (index, rewrite, search), then the answer from the excerpts found. Returns
        the summed usage of the rewrite and answer calls."""
        await self.emit(
            run_line(rid, ToolCallStartEvent(tool_call_id=f"{rid}.search", tool_call_name=SEARCH_TOOL, parent_message_id=message_id))
        )
        index = await self.book_index(rid, ask)  # outside REQUEST_TIMEOUT: a first build can take minutes
        deadline = asyncio.get_running_loop().time() + REQUEST_TIMEOUT
        async with asyncio.timeout_at(deadline):
            search, usage = await self.search_book(rid, ask, llm, index)
        if not search.passages:  # nothing searchable: the answer is known without asking the LLM
            await open_text()
            await self.emit(run_line(rid, TextMessageContentEvent(message_id=message_id, delta=NOT_FOUND)))
            return usage
        async with asyncio.timeout_at(deadline):
            return add_usage(usage, await self.answer(rid, llm, book_messages(ask, search), open_text, message_id))

    async def run_ask(self, req: dict) -> None:
        rid = req["id"]
        thread_id = thread_id_of(req.get("out_dir"))
        message_id = f"{rid}.answer"
        text_open = False

        async def open_text() -> None:
            nonlocal text_open
            if not text_open:
                text_open = True
                await self.emit(run_line(rid, TextMessageStartEvent(message_id=message_id, role="assistant")))

        async def end(event: BaseEvent) -> None:
            """Close the answer message (if it was opened), then send the run's final event."""
            nonlocal text_open
            if text_open:
                text_open = False
                await self.emit(run_line(rid, TextMessageEndEvent(message_id=message_id)))
            await self.emit(run_line(rid, event))

        try:
            await self.emit(run_line(rid, RunStartedEvent(thread_id=thread_id, run_id=rid)))
            ask = await asyncio.to_thread(parse_ask, req)
            llm = await asyncio.to_thread(self.llm_for, model_of(req))  # asks the gateway for its providers and sign-ins
            if ask.scope == BOOK:
                usage = await self.answer_book(rid, ask, llm, open_text, message_id)
            else:
                messages = await asyncio.to_thread(passage_messages, ask)  # read the paragraph map (can be tens of MB) off the event loop
                async with asyncio.timeout(REQUEST_TIMEOUT):
                    usage = await self.answer(rid, llm, messages, open_text, message_id)
            await open_text()  # an empty answer is still one (empty) assistant message
            await end(RunFinishedEvent(thread_id=thread_id, run_id=rid, result={"usage": usage}))
        except asyncio.CancelledError:
            await end(RunErrorEvent(message="Đã dừng theo yêu cầu", code=CANCELLED))
            raise
        except TimeoutError:
            await end(RunErrorEvent(message="Hết thời gian chờ câu trả lời", code=TIMEOUT))
        except BadRequest as e:
            await end(RunErrorEvent(message=redact(str(e)), code=BAD_REQUEST))
        except (BookIndexError, EmbedModelError) as e:
            await end(RunErrorEvent(message=redact(str(e)), code=INDEX_FAILED))
        except IndexCancelled:
            await end(RunErrorEvent(message="Việc lập chỉ mục sách bị dừng giữa chừng; hãy hỏi lại.", code=INDEX_FAILED))
        except (LLMError, RuntimeError) as e:
            await end(RunErrorEvent(message=redact(str(e)), code=LLM_FAILED))
        except Exception as e:  # noqa: BLE001 - one broken request must not kill the process
            await end(RunErrorEvent(message=redact(f"{type(e).__name__}: {e}"), code=INTERNAL))
        finally:
            self.tasks.pop(rid, None)

    async def answer(self, rid: str, llm: LLM, messages: list[dict], open_text, message_id: str) -> dict | None:
        """Stream the LLM answer as text events; returns its usage."""
        usage = None
        async for part in llm.astream(messages):
            if "delta" in part:
                await open_text()
                await self.emit(run_line(rid, TextMessageContentEvent(message_id=message_id, delta=part["delta"])))
            else:
                usage = part["usage"]
        return usage

    async def handle_line(self, line: str) -> None:
        try:
            req = json.loads(line)
        except ValueError:
            await self.emit({"type": "error", "message": "Dòng request không phải JSON"})
            return
        if not isinstance(req, dict):
            await self.emit({"type": "error", "message": "Request phải là một đối tượng JSON"})
            return
        rid = req.get("id")
        if not field_valid(AskRequest, "id", rid) or not isinstance(rid, str):  # string of 1-100 characters, same rule for ask and cancel
            await self.emit({"type": "error", "message": "Request thiếu id"})
            return
        kind = req.get("type")
        if kind == "cancel":
            task = self.tasks.get(rid)
            if task:
                task.cancel()
            return
        if kind != "ask":
            await self.emit(run_error(rid, "type phải là ask hoặc cancel", BAD_REQUEST))
            return
        if rid in self.tasks:
            await self.emit(run_error(rid, "id đang được dùng", BUSY))
            return
        if len(self.tasks) >= MAX_CONCURRENT:
            await self.emit(run_error(rid, "Quá nhiều câu hỏi đang chạy cùng lúc", BUSY))
            return
        self.tasks[rid] = asyncio.create_task(self.run_ask(req))

    async def shutdown(self) -> None:
        tasks = list(self.tasks.values())
        for t in tasks:
            t.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)


TOO_LONG = object()  # request line longer than MAX_LINE


def read_stdin_lines(loop: asyncio.AbstractEventLoop, lines: asyncio.Queue) -> None:
    """Read stdin line by line in a separate thread and push the lines into `lines`; at end of stdin push b"". A line longer than
    MAX_LINE is discarded up to its end and reported as TOO_LONG.

    asyncio pipes are not used because the Windows event loop cannot read the anonymous pipe the app connects to stdin. Reading
    uses os.read rather than sys.stdin.buffer: this thread is still blocked reading when the process exits, and if it holds the
    stdin buffer lock then Python aborts the process (SIGABRT) during cleanup."""
    put = lambda item: loop.call_soon_threadsafe(lines.put_nowait, item)  # noqa: E731
    buf, skipping = bytearray(), False
    try:
        while chunk := os.read(sys.stdin.fileno(), 1 << 16):
            buf += chunk
            while (end := buf.find(b"\n")) >= 0:
                line = bytes(buf[: end + 1])
                del buf[: end + 1]
                if skipping:
                    skipping = False
                else:
                    put(line)
            if len(buf) > MAX_LINE:
                if not skipping:
                    put(TOO_LONG)
                buf.clear()
                skipping = True
        if buf and not skipping:
            put(bytes(buf))
    except (OSError, ValueError):  # a broken stdin counts as end of stdin: the process exits instead of hanging
        pass
    finally:
        put(b"")


async def serve(args) -> int:
    from .cli import isolate_stdout

    out = isolate_stdout()
    stop = asyncio.Event()
    write_lock = asyncio.Lock()

    async def emit(event: dict) -> None:
        line = redact(
            json.dumps(event, ensure_ascii=False), patterns=False
        )  # error messages are already fully redacted where they are created; a valid answer must not have `sk-...` turned into `***`
        async with write_lock:
            try:
                out.write(line + "\n")
                out.flush()
            except (BrokenPipeError, ValueError):  # the app died or closed stdout: exit, do not leave an orphan process
                stop.set()

    loop = asyncio.get_running_loop()
    if sys.platform != "win32":  # Windows: no such signals for the event loop; the app stops the core by ending the whole process tree
        for sig in (signal.SIGTERM, signal.SIGINT):
            loop.add_signal_handler(sig, stop.set)
    lines: asyncio.Queue = asyncio.Queue()
    threading.Thread(target=read_stdin_lines, args=(loop, lines), daemon=True).start()
    assistant = Assistant(emit, args.env_file, args.api_base)
    await emit({"type": "ready", "version": __version__})
    try:
        while not stop.is_set():
            read = asyncio.ensure_future(lines.get())
            waiter = asyncio.ensure_future(stop.wait())
            done, _ = await asyncio.wait({read, waiter}, return_when=asyncio.FIRST_COMPLETED)
            waiter.cancel()
            if read not in done:
                read.cancel()
                break
            raw = read.result()
            if raw is TOO_LONG:
                await emit({"type": "error", "message": "Request quá lớn"})
                continue
            if not raw:  # EOF: the app closed stdin
                break
            line = raw.decode("utf-8", errors="replace").strip()
            if line:
                await assistant.handle_line(line)
    finally:
        await assistant.shutdown()
    return 0


def run(args) -> int:
    return asyncio.run(serve(args))
