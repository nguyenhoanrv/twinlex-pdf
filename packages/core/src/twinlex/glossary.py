"""Pass 0 of the Vietnamese layer: extract and review a glossary for a PDF before translating it.

Steps:
  1. Extract text per page (pypdfium2), split into chunks of about 600 tokens like BabelDOC.
  2. Summarise the document and guess its field from the opening part (1 LLM call).
  3. Extract terms from each chunk (in parallel), with the field glossary as reference.
  4. Merge: case-insensitive, plurals folded into the singular, entries that do not occur in the text dropped,
     translation chosen by vote, the field glossary wins on conflict.
  5. Review with the LLM by rules (keep proper names, use standard terms, drop entries that are not terms).
  6. Write the source,target,tgt_lng CSV for pdf2zh_next (--glossaries) and a JSON report next to it.
"""

import csv
import hashlib
import json
import re
import threading
from collections.abc import Callable, Sequence
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING

from . import __version__, resource_path
from .cjk import strip_cjk_spaces
from .llm import LLM
from .term_match import occurrence, searchable

if TYPE_CHECKING:
    from .resume import ResumeStore

CHUNK_TOKENS = 600  # as in BabelDOC; trying 1200 lost terms and translated "task" as both "nhiệm vụ" and "tác vụ"
BASE_CHUNK_TOKENS = 600  # the chunk size the 30-terms-per-chunk limit was set for
CHARS_PER_TOKEN = 4
REVIEW_BATCH = 60
MAX_TRIMMED_SHARE = 0.3  # if cutting the references would remove over 30% of the text, the heading was misdetected: do not cut
# Short Japanese papers (JXIV, 4–7 pages) have reference lists taking 33–56% of the text (measured in the spike): a looser
# threshold; a 文献/参考文献 heading on a line of its own is reliable enough
MAX_TRIMMED_SHARE_BY_LANG = {"en": MAX_TRIMMED_SHARE, "ja": 0.7}

EXTRACT_PROMPT = """You are an expert terminologist for the field: {domain}. Extract key terms from the text below and translate them into Vietnamese.

Extraction rules:
1. Include only named entities (people, organizations, datasets, conferences, model and system names, theorem/algorithm names) and domain-specific nouns or noun phrases essential to meaning.
2. No full sentences, no function words, no generic academic nouns (model, case, property, result) unless part of a standard term. Minimal noun phrases, at most 5 words unless a named entity.
3. No mathematical items: variables, symbols, formula fragments.
4. No table headers, column labels, section titles, or single everyday English words (System, Test, Dev, Human, Average, Tasks, parameters). They are not terminology.
5. Each term once, in order of first appearance. Use the singular form. At most {max_terms} terms per text.

Translation rules:
1. Keep unchanged in Vietnamese (tgt = src): proper names, model and system names, acronyms, dataset and conference names, paper titles, library names.
2. If the term is in the reference glossary, use its translation exactly.
3. Otherwise use the established Vietnamese technical term of this field; stay consistent.

Document summary (for context): {summary}

{reference}
Output ONLY a valid JSON array of objects {{"src": "...", "tgt": "..."}}. No comments, no backticks. If no terms: [].

Text:
```
{text}
```
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

SUMMARY_PROMPT = """Đọc phần đầu của một tài liệu dưới đây. Trả về JSON với hai trường:
- "domain": ngành của tài liệu, ngắn gọn bằng tiếng Việt (ví dụ "trí tuệ nhân tạo / xử lý ngôn ngữ tự nhiên").
- "summary": tóm tắt tài liệu trong 3 câu tiếng Việt, nêu rõ chủ đề và loại tài liệu (bài báo, sách, giáo trình...).
Chỉ trả JSON.

Phần đầu tài liệu:
```
{text}
```
"""

REVIEW_PROMPT = """Bạn là chuyên gia thuật ngữ ngành {domain}, đang soát bảng thuật ngữ Anh→Việt rút tự động từ tài liệu sau: {summary}

Với MỖI mục trong bảng, quyết định một trong ba hành động:
- "keep": bản dịch đúng, giữ nguyên.
- "fix": bản dịch sai hoặc không chuẩn, cho bản dịch đúng trong trường "tgt".
- "drop": mục không phải thuật ngữ (một câu, một mảnh câu, biến toán học, từ phổ thông) hoặc không nên ghim.

Luật:
1. CHỈ giữ nguyên tiếng Anh (tgt = src) với: tên riêng, tên mô hình và hệ thống cụ thể (BERT, ELMo, OpenAI GPT), từ viết tắt đứng một mình (NSP, NLI, GLUE), tên tập dữ liệu, tên hội nghị, tên bài báo, tên thư viện. Không dịch tên hội nghị hay địa danh trong phần ghi chú xuất bản.
2. Cụm danh từ thường của ngành (input embedding, downstream task, NLP task, position embedding, masking procedure, left-to-right, hyperparameter, computational linguistics) PHẢI dịch sang tiếng Việt, giữ từ viết tắt bên trong nếu có (ví dụ "tác vụ NLP", "embedding vị trí"). Không được "sửa" bằng cách đổi bản dịch tiếng Việt thành tiếng Anh.
3. Dùng bản dịch đã thông dụng trong sách và giáo trình tiếng Việt của ngành. Nếu tiếng Việt chưa có từ ổn định thì giữ tiếng Anh kèm nghĩa trong ngoặc.
4. Nhất quán: cùng một gốc phải dịch cùng một kiểu (recurrent luôn là "hồi tiếp"; task luôn là "tác vụ"; layer luôn là "lớp").
5. Bỏ ("drop") các mục là tiêu đề cột bảng, tiêu đề mục, từ phổ thông đứng một mình (System, Test, Dev, Human, Average, Tasks, parameters), mảnh câu, hoặc biến toán học. Không sửa chính tả của src.
6. Bảng ngành dưới đây là chuẩn, không được sửa khác đi:
{reference}

Bảng cần soát (JSON):
{entries}

Trả về ONLY một JSON array, mỗi phần tử {{"src": "...", "tgt": "...", "action": "keep|fix|drop", "note": "lý do ngắn nếu fix hoặc drop"}}. Giữ đúng src như đầu vào, không thêm mục mới, không bỏ sót mục nào.
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

EXTRACT_PROMPT_JA = """You are an expert terminologist for the field: {domain}. Extract key terms from the Japanese text below and translate them into Vietnamese.

Extraction rules:
1. Include only named entities (people, organizations, datasets, conferences, model and system names, theorem/algorithm names) and domain-specific nouns or noun phrases essential to meaning.
2. No full sentences, no particles or function words, no generic academic nouns (本研究, 提案手法, 結果, 手法, 問題, 場合) unless part of a standard term. Minimal noun phrases; a named entity may be longer.
3. No mathematical items: variables, symbols, formula fragments.
4. No table headers, column labels, section titles, or single everyday words (表, 図, 比較, 評価, 全体). They are not terminology.
5. Write each term (src) exactly as it appears in the text, in Japanese script without spaces, in its base noun form (no particles, no verb endings). Terms written in Latin letters (GPT-4, BERT) stay as they are. Each term once, in order of first appearance. At most {max_terms} terms per text.

Translation rules:
1. Keep unchanged in Vietnamese (tgt = src): model and system names, acronyms, dataset and library names written in Latin letters.
2. Names of people and places: use the romaji given in the document if any, otherwise Hepburn romaji in the order Family name, Given name. Names of companies, organizations and products: use the official Latin form (富士通 → Fujitsu); if none, romaji.
3. If the term is in the reference glossary, use its translation exactly.
4. Otherwise use the established Vietnamese technical term of this field (katakana loanwords and kanji compounds are translated, not transliterated); stay consistent. If Vietnamese has no stable term, keep the English technical term in tgt.

Document summary (for context): {summary}

{reference}
Output ONLY a valid JSON array of objects {{"src": "...", "tgt": "..."}}. No comments, no backticks. If no terms: [].

Text:
```
{text}
```
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

REVIEW_PROMPT_JA = """Bạn là chuyên gia thuật ngữ ngành {domain}, đang soát bảng thuật ngữ Nhật→Việt rút tự động từ tài liệu sau: {summary}

Với MỖI mục trong bảng, quyết định một trong ba hành động:
- "keep": bản dịch đúng, giữ nguyên.
- "fix": bản dịch sai hoặc không chuẩn, cho bản dịch đúng trong trường "tgt".
- "drop": mục không phải thuật ngữ (một câu, một mảnh câu, biến toán học, từ phổ thông, trợ từ) hoặc không nên ghim.

Luật:
1. CHỈ giữ nguyên (tgt = src) với mục viết bằng chữ Latin: tên mô hình và hệ thống cụ thể (BERT, GPT-4), từ viết tắt đứng một mình (LLM, NLI), tên tập dữ liệu, tên thư viện. Mục viết bằng chữ Nhật (kanji, kana) KHÔNG được để nguyên: phải dịch sang tiếng Việt, hoặc phiên âm romaji nếu là tên người, địa danh.
2. Tên người, địa danh: romaji có trong tài liệu, không có thì Hepburn, thứ tự Họ Tên. Tên công ty, tổ chức, sản phẩm: dạng Latin chính thức (富士通 là Fujitsu), không có thì romaji.
3. Cụm danh từ thường của ngành, kể cả từ katakana mượn tiếng Anh (データセット, ファインチューニング) và từ ghép kanji (機械翻訳, 拡散モデル), PHẢI dịch sang tiếng Việt thông dụng trong sách và giáo trình tiếng Việt của ngành, giữ từ viết tắt bên trong nếu có. Không được "sửa" bằng cách đổi bản dịch tiếng Việt thành tiếng Anh hay chữ Nhật. Nếu tiếng Việt chưa có từ ổn định thì giữ thuật ngữ tiếng Anh kèm nghĩa trong ngoặc.
4. Nhất quán: cùng một gốc phải dịch cùng một kiểu (翻訳 luôn là "dịch"; 学習 luôn là "huấn luyện" hay "học" theo ngành, không đổi giữa các mục).
5. Bỏ ("drop") các mục là tiêu đề cột bảng, tiêu đề mục, từ phổ thông đứng một mình (本研究, 提案手法, 結果, 表, 図), mảnh câu có trợ từ (に対する, を用いた), hoặc biến toán học. Không sửa chính tả của src.
6. Bảng ngành dưới đây là chuẩn, không được sửa khác đi:
{reference}

Bảng cần soát (JSON):
{entries}

Trả về ONLY một JSON array, mỗi phần tử {{"src": "...", "tgt": "...", "action": "keep|fix|drop", "note": "lý do ngắn nếu fix hoặc drop"}}. Giữ đúng src như đầu vào, không thêm mục mới, không bỏ sót mục nào.
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

EXTRACT_PROMPTS = {"en": EXTRACT_PROMPT, "ja": EXTRACT_PROMPT_JA}
REVIEW_PROMPTS = {"en": REVIEW_PROMPT, "ja": REVIEW_PROMPT_JA}
CHARS_PER_TOKEN_BY_LANG = {"en": CHARS_PER_TOKEN, "ja": 1}  # Japanese: about one char per token, so a 600-token chunk is 600 characters

VIET_CHARS = set("ăâđêôơưàáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵ")


def raw_page_texts(pdf: Path) -> list[str]:
    """Text of each page, with line breaks kept (to recognise headings that stand on a line of their own)."""
    import pypdfium2 as pdfium

    doc = pdfium.PdfDocument(str(pdf))
    pages = []
    for i in range(len(doc)):
        raw = doc[i].get_textpage().get_text_range().replace("\r\n", "\n")
        raw = re.sub(r"-\n(?=[a-z])", "", raw)
        pages.append(
            strip_cjk_spaces(raw.replace("￾", "").replace("­", ""))
        )  # Japanese PDFs: a space inserted at a line break makes the heading "文 献" fail to match
    return pages


def flatten(raw: str) -> str:
    """One continuous line: whitespace collapsed into one space, except that no space is left between two CJK characters (a line
    break inside Japanese text is not a word boundary)."""
    return strip_cjk_spaces(re.sub(r"\s+", " ", raw.replace("\n", " ")).strip())


def page_texts(pdf: Path) -> list[str]:
    return [flatten(raw) for raw in raw_page_texts(pdf)]


PAGE_SEP = "\n\f\n"
REFERENCES_HEADING = re.compile(
    r"^[ \t]*(?:[\d０-９]+[.．]?[ \t\u3000]+)?(?:references|bibliography|参考文献|引用文献|文献)[ \t]*$", re.I | re.M
)
APPENDIX_HEADING = re.compile(
    r"^[ \t]*(?:[Aa]ppendix\b[^\n]*|APPENDIX\b[^\n]*|付録[^\n]*|[A-Z][ \t]+[A-Z][a-z]+(?:[ \t]+[A-Za-z]+){1,8})[ \t]*$", re.M
)


def split_references(raw_pages: list[str], source_lang: str = "en") -> tuple[list[str], str]:
    """Drop the reference list: from a References/Bibliography (or 参考文献, 引用文献, 文献) heading on a line of its own (its last
    occurrence) to the end of the document, except an appendix (an Appendix, 付録 or "A Section name" heading) if one follows.
    Returns (the trimmed pages, the text removed; empty if nothing was cut). Does not cut when the removed part exceeds
    `MAX_TRIMMED_SHARE_BY_LANG` of the text (the heading sits in the body)."""
    joined = PAGE_SEP.join(raw_pages)  # the page break sits between two newlines so a heading at the top of a page still starts a line
    found = list(REFERENCES_HEADING.finditer(joined))
    if not found:
        return raw_pages, ""
    start = found[-1].start()
    appendix = APPENDIX_HEADING.search(joined, found[-1].end())
    end = appendix.start() if appendix else len(joined)
    if end - start > MAX_TRIMMED_SHARE_BY_LANG[source_lang] * len(joined):
        return raw_pages, ""
    return (joined[:start] + joined[end:]).split(PAGE_SEP), joined[start:end]


def trim_references(raw_pages: list[str], source_lang: str = "en") -> tuple[list[str], int]:
    """Like `split_references`; returns (the trimmed pages, the number of characters removed)."""
    pages, removed = split_references(raw_pages, source_lang)
    return pages, len(removed)


def reference_region(pdf: Path) -> str:
    """Text of the reference list of `pdf` with all whitespace removed ("" if none): the proxy uses it to recognise Japanese
    reference entries."""
    return re.sub(r"\s+", "", split_references(raw_page_texts(pdf), "ja")[1])


def glossary_terms(path: Path | None) -> dict[str, str]:
    """Terms of the glossary `path`, in a form safe to put into a Markdown table in a request: entries with `|`, `#` or a line break in the
    source are dropped; those characters are also removed from the translation."""
    out: dict[str, str] = {}
    for src, tgt in _read_rows(path):
        src = strip_cjk_spaces(src)
        tgt = re.sub(r"[|#\r\n]+", " ", tgt).strip()
        if src and tgt and not re.search(r"[|#\r\n]", src):
            out.setdefault(src, tgt)
    return out


SENTENCE_END = re.compile(r"(?<=[。．！？])|(?<=[.!?])\s+")  # Japanese sentences end at 。．！？ with no space after


def chunks_of(pages: list[str], chunk_tokens: int = CHUNK_TOKENS, chars_per_token: int = CHARS_PER_TOKEN) -> list[str]:
    limit = chunk_tokens * chars_per_token
    out = []
    for text in pages:
        buf = ""
        for s in SENTENCE_END.split(text):
            if len(buf) + len(s) + 1 > limit and buf:
                out.append(buf)
                buf = ""
            buf = f"{buf} {s}".strip()
        if buf:
            out.append(buf)
    return [c for c in out if len(c) > 80]


def norm(s: str) -> str:
    return re.sub(r"\s+", " ", s.strip().lower())


def singular(key: str) -> str:
    if key.endswith("ies") and len(key) > 4:
        return key[:-3] + "y"
    if key.endswith(("ses", "xes", "ches", "shes")) and len(key) > 4:
        return key[:-2]
    if key.endswith("s") and not key.endswith("ss") and len(key) > 3:
        return key[:-1]
    return key


CORE_TABLES = {"en": "ai-vi.csv", "ja": "ai-vi.ja.csv"}


def core_table(source_lang: str = "en") -> Path:
    """The bundled field glossary for the source language (`--core` overrides it)."""
    return resource_path("data", CORE_TABLES[source_lang])


def load_core(path: Path | None) -> dict[str, tuple[str, str]]:
    """norm(source) -> (source, target)"""
    if not path:
        return {}
    core = {}
    with open(path, encoding="utf-8-sig", newline="") as f:
        for row in csv.DictReader(f):
            if row.get("source") and row.get("target"):
                core[norm(row["source"])] = (row["source"].strip(), row["target"].strip())
    return core


def parse_json_array(text: str):
    cleaned = re.sub(r"^```(?:json)?\s*|\s*```$", "", text.strip(), flags=re.S)
    try:
        value = json.loads(cleaned)
    except json.JSONDecodeError:
        m = re.search(r"\[.*\]", cleaned, re.S)
        if not m:
            return None
        try:
            value = json.loads(m.group(0))
        except json.JSONDecodeError:
            return None
    return value if isinstance(value, list) else [value]


def looks_vietnamese(s: str) -> bool:
    return any(c in VIET_CHARS for c in s.lower())


def is_proper_like(src: str) -> bool:
    """A proper name, acronym or capitalised phrase: allowed to stay in English."""
    return src.isupper() or all(w[:1].isupper() or not w[:1].isalpha() for w in src.split())


def suspicious_fix(src: str, before: str, after: str) -> bool:
    """A 'fix' that turns the Vietnamese translation of an ordinary noun phrase into English: ignore it."""
    return looks_vietnamese(before) and not looks_vietnamese(after) and not is_proper_like(src)


def reference_block(core: dict, text: str) -> str:
    plain = searchable(text)
    hits = [(s, t) for s, t in core.values() if occurrence(s, plain)]
    if not hits:
        return ""
    return "Reference glossary (use these translations exactly):\n" + "\n".join(f"- {s} → {t}" for s, t in hits) + "\n"


def write_glossary_csv(path: Path, core: dict, entries: list[dict]) -> int:
    """Write the CSV for pdf2zh_next: the field glossary first, then the document's terms. Returns the number of rows."""
    path.parent.mkdir(parents=True, exist_ok=True)
    seen = set()
    with open(path, "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["source", "target", "tgt_lng"])
        for s, t in list(core.values()) + [(m["src"], m["tgt"]) for m in entries]:
            if norm(s) not in seen:
                w.writerow([s, t, "vi"])
                seen.add(norm(s))
    return len(seen)


def _read_rows(path: Path | None) -> list[tuple[str, str]]:
    if not path or not path.is_file():
        return []
    with open(path, encoding="utf-8-sig", newline="") as f:
        return [((r.get("source") or "").strip(), (r.get("target") or "").strip()) for r in csv.DictReader(f)]


def merge_book_glossary(book_csv: Path | None, new_csv: Path, out_csv: Path) -> int:
    """Merge the glossary of the new pages into the book's glossary: rows already in `book_csv` keep their translation, new rows (by
    `norm`) are added. Writes `out_csv` (may be the same file as `new_csv`). Returns the number of rows."""
    rows: dict[str, tuple[str, str]] = {}
    for src, tgt in [*_read_rows(book_csv), *_read_rows(new_csv)]:
        if src and tgt:
            rows.setdefault(norm(src), (src, tgt))
    out_csv.parent.mkdir(parents=True, exist_ok=True)
    with open(out_csv, "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["source", "target", "tgt_lng"])
        for src, tgt in rows.values():
            w.writerow([src, tgt, "vi"])
    return len(rows)


def merge_book_reports(old: dict, new: dict, pages_spec: str) -> dict:
    """The book's pass-0 report after an append: keeps the summary, field and fingerprint of the first part (the fingerprint no longer
    has a `pages` key since the glossary now covers the whole book), adds the new pages' term entries and changes, and records the
    new part's extraction in `appended`."""
    if not old:
        return new
    seen = {norm(str(e.get("src", ""))) for e in old.get("entries", [])}
    entries = [*old.get("entries", []), *(e for e in new.get("entries", []) if norm(str(e.get("src", ""))) not in seen)]
    return {
        **old,
        "entries": entries,
        "merged": len(entries),
        "review_changes": [*old.get("review_changes", []), *new.get("review_changes", [])],
        "fingerprint": {**old.get("fingerprint", {}), "pages": None},
        "appended": [
            *old.get("appended", []),
            {
                "pages": pages_spec,
                "model": new.get("model"),
                "domain": new.get("domain"),
                "usage": new.get("usage"),
                "failed_calls": new.get("failed_calls", 0),
            },
        ],
    }


def cost_text(llm) -> str:
    cost = llm.usage_report()["cost_usd"]
    return "" if cost is None else f" | ≈ {cost:.4f} USD"


def sha256_of(path: Path | None) -> str | None:
    if not path or not Path(path).is_file():
        return None
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def fingerprint(  # noqa: PLR0913 - positional interface used by the pipeline and tests
    pdf: Path,
    pages_spec: str | None,
    core_csv: Path | None,
    model: str,
    review: bool,
    chunk_tokens: int = CHUNK_TOKENS,
    source_lang: str = "en",
) -> dict:
    """Everything that changes the result of pass 0: two runs with the same fingerprint can reuse the glossary.

    `source_lang` enters the fingerprint only when it is not `en`: old reports (without the key) are still English."""
    return {
        "pdf_sha256": sha256_of(pdf),
        "pages": pages_spec or None,
        "core_sha256": sha256_of(core_csv),
        "model": model,
        "review": review,
        "chunk_tokens": chunk_tokens,
        "version": __version__,
        **({"source_lang": source_lang} if source_lang != "en" else {}),
    }


def reusable_glossary(out_csv: Path, expected: dict, other_models: Sequence[str] = ()) -> bool:
    """A glossary already exists at `out_csv`, and the report next to it records the same fingerprint. The glossary may also come from one
    of `other_models`: those whose unfinished translation this run goes on with."""
    report = out_csv.with_suffix(".report.json")
    if not out_csv.is_file() or not report.is_file():
        return False
    try:
        saved = json.loads(report.read_text(encoding="utf-8"))
        made = saved.get("fingerprint")
        if isinstance(made, dict) and made.get("model") in other_models:
            made = {**made, "model": expected["model"]}
        return made == expected and saved.get("failed_calls", 1) == 0  # a glossary with failed calls is not reused
    except (OSError, ValueError):
        return False


@dataclass
class GlossaryJob:
    """Inputs of pass 0. `run()` does exactly what `extract_glossary` does, taking the same parameters as fields."""

    pdf: Path
    out_csv: Path
    llm: LLM
    core_csv: Path | None = None
    workers: int = 4
    review: bool = True
    log: Callable = print
    progress: Callable[[int, int], None] | None = None
    pages: list[int] | None = None
    pages_spec: str | None = None
    chunk_tokens: int = CHUNK_TOKENS
    identity: Path | None = None
    resume: "ResumeStore | None" = None
    source_lang: str = "en"

    def run(self) -> dict:
        """`progress(current, total)` is called after each chunk is extracted (from several threads, under a lock).

        `pages` are the page indexes (0-based) that will be translated; only those pages, excluding the references, are used to extract
        terms. The summary and field guess still read the opening part of the document for context.
        `identity` is the original PDF used for the fingerprint when `pdf` is an OCR'd copy (the OCR output can differ byte-wise
        between runs).
        `resume` (ResumeStore): the summary and the chunks already extracted by an earlier failed or cancelled run are reused without
        calling the LLM; newly extracted chunks are written to it."""
        log = self.log
        raw_pages = raw_page_texts(self.pdf)
        all_pages = [flatten(r) for r in raw_pages]
        summary_text = " ".join(all_pages)[:6000]
        trimmed, removed_chars = trim_references(raw_pages, self.source_lang)
        if removed_chars:
            log(f"bỏ phần tham khảo: {removed_chars} ký tự")
        kept = [flatten(trimmed[i]) for i in (range(len(trimmed)) if self.pages is None else self.pages) if i < len(trimmed)]
        full_text = " ".join(kept)
        chunks = chunks_of(kept, self.chunk_tokens, CHARS_PER_TOKEN_BY_LANG[self.source_lang])
        core = load_core(self.core_csv)
        log(
            f"{self.pdf.name}: {len(all_pages)} trang ({len(kept)} trang dùng để rút), "
            f"{len(full_text)} ký tự, {len(chunks)} khối, bảng ngành {len(core)} mục"
        )

        domain, summary = self._summarize(summary_text)
        log(f"ngành: {domain}\ntóm tắt: {summary}")

        raw = self._extract_all(chunks, core, domain, summary)
        log(f"rút được {len(raw)} cặp thô từ {len(chunks)} khối")

        merged, dropped_absent, core_overrides = _merge_pairs(raw, full_text, core)
        log(f"sau gộp: {len(merged)} mục ({core_overrides} trùng bảng ngành, bỏ {dropped_absent} mục không có trong văn bản)")

        changes: list[dict] = []
        doc_entries = [m for m in merged if m["origin"] == "doc"]
        if self.review and doc_entries:
            changes = self._review(doc_entries, core, domain, summary)
            counts = {a: sum(1 for c in changes if c["action"] == a) for a in ("fix", "drop", "rejected-fix")}
            log(f"soát: {counts['fix']} sửa, {counts['drop']} bỏ, {counts['rejected-fix']} sửa bị từ chối (đổi tiếng Việt thành tiếng Anh)")

        final = [m for m in merged if not m.get("dropped")]
        rows = write_glossary_csv(self.out_csv, core, final)
        llm = self.llm
        report = {
            "pdf": str(self.pdf),
            "model": llm.model,
            "domain": domain,
            "summary": summary,
            "chunks": len(chunks),
            "raw_pairs": len(raw),
            "merged": len(merged),
            "dropped_absent": dropped_absent,
            "core_overrides": core_overrides,
            "review_changes": changes,
            "entries": final,
            "usage": llm.usage_report(),
            "references_removed_chars": removed_chars,
            "chunk_tokens": self.chunk_tokens,
            "failed_calls": llm.failed_calls,
            "fingerprint": fingerprint(
                self.identity or self.pdf, self.pages_spec, self.core_csv, llm.model, self.review, self.chunk_tokens, self.source_lang
            ),
        }
        report_path = self.out_csv.with_suffix(".report.json")
        report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
        log(
            f"ghi {self.out_csv} ({rows} dòng) và {report_path} | tokens vào={llm.usage['prompt_tokens']} "
            f"ra={llm.usage['completion_tokens']} gọi={llm.usage['calls']}{cost_text(llm)}"
        )
        return report

    def _summarize(self, summary_text: str) -> tuple[str, str]:
        """The document's field and summary: 1 LLM call, or taken back from `resume`."""
        resume = self.resume
        summary_answer = resume.summary() if resume is not None else None
        if summary_answer is None:
            summary_answer = self.llm.ask(SUMMARY_PROMPT.format(text=summary_text))
            if resume is not None and summary_answer:  # an empty string means the call failed: ask again next time
                resume.put_summary(summary_answer)
        summary_raw = parse_json_array(summary_answer)
        summary_obj = summary_raw[0] if summary_raw and isinstance(summary_raw[0], dict) else {}
        return summary_obj.get("domain") or "không rõ", summary_obj.get("summary") or ""

    def _extract_all(self, chunks: list[str], core: dict, domain: str, summary: str) -> list[tuple[str, str]]:
        """Raw term pairs of every chunk, extracted in parallel, in chunk order."""
        max_terms = 30 * self.chunk_tokens // BASE_CHUNK_TOKENS
        resume, progress = self.resume, self.progress
        done_chunks = 0
        stopped = False  # a chunk failed: the calls still in flight finish later and must not report progress after the run's last event
        done_lock = threading.Lock()

        def extract(chunk: str):
            nonlocal done_chunks
            pairs = resume.chunk(chunk) if resume is not None else None
            if pairs is None:
                prompt = EXTRACT_PROMPTS[self.source_lang].format(
                    domain=domain, summary=summary, reference=reference_block(core, chunk), text=chunk, max_terms=max_terms
                )
                answer = self.llm.ask(prompt)
                pairs = []
                for it in parse_json_array(answer) or []:
                    if isinstance(it, dict) and it.get("src") and it.get("tgt"):
                        src, tgt = str(it["src"]).strip(), str(it["tgt"]).strip()
                        if 0 < len(src) < 100 and tgt:
                            pairs.append((src, tgt))
                if resume is not None and answer:  # an empty string means the call failed: extract this chunk again next time
                    resume.put_chunk(chunk, pairs)
                    resume.save()
            if progress:
                with done_lock:
                    done_chunks += 1
                    if not stopped:
                        progress(done_chunks, len(chunks))
            return pairs

        pool = ThreadPoolExecutor(max_workers=self.workers)
        try:
            raw = [p for lst in pool.map(extract, chunks) for p in lst]
        except BaseException:  # cancel (KeyboardInterrupt) or error: drop unstarted chunks instead of waiting for all of them to finish
            with done_lock:
                stopped = True
            pool.shutdown(wait=False, cancel_futures=True)
            raise
        pool.shutdown()
        return raw

    def _review(self, doc_entries: list[dict], core: dict, domain: str, summary: str) -> list[dict]:
        """Review the document's entries with the LLM in batches. Modifies `doc_entries` in place (`tgt`, `dropped`), returns the list of
        changes."""
        ref_lines = "\n".join(f"- {s} → {t}" for s, t in core.values()) or "(không có)"
        batches = [doc_entries[i : i + REVIEW_BATCH] for i in range(0, len(doc_entries), REVIEW_BATCH)]

        def review_batch(batch: list[dict]) -> list:
            entries_json = json.dumps([{"src": m["src"], "tgt": m["tgt"]} for m in batch], ensure_ascii=False)
            return (
                parse_json_array(
                    self.llm.ask(
                        REVIEW_PROMPTS[self.source_lang].format(domain=domain, summary=summary, reference=ref_lines, entries=entries_json)
                    )
                )
                or []
            )

        with ThreadPoolExecutor(max_workers=self.workers) as review_pool:  # batches are independent; apply results in order for stability
            reviews = list(review_pool.map(review_batch, batches))
        changes: list[dict] = []
        for batch, result in zip(batches, reviews):
            _apply_review(batch, result, changes)
        return changes


def _merge_pairs(raw: list[tuple[str, str]], full_text: str, core: dict) -> tuple[list[dict], int, int]:
    """Merge raw pairs: case-insensitive, plurals folded into the singular, entries absent from the text dropped, translation chosen
    by vote, the field glossary wins on conflict. Returns (merged entries sorted by occurrence count, number of entries dropped,
    number of entries matching the field glossary)."""
    low_text = full_text.lower()
    groups: dict[str, dict] = {}
    for src, tgt in raw:
        g = groups.setdefault(singular(norm(src)), {"sources": {}, "targets": {}, "first": src})
        g["sources"][src] = g["sources"].get(src, 0) + 1
        t = g["targets"].setdefault(norm(tgt), {"text": tgt, "votes": 0})
        t["votes"] += 1

    merged, dropped_absent, core_overrides = [], 0, 0
    for key, g in groups.items():
        count = low_text.count(key) or low_text.count(norm(g["first"]))
        if count == 0:
            dropped_absent += 1
            continue
        display_src = max(g["sources"], key=g["sources"].get)
        if key in core or norm(display_src) in core:
            core_src, core_tgt = core.get(key) or core[norm(display_src)]
            merged.append({"src": core_src, "tgt": core_tgt, "count": count, "origin": "core"})
            core_overrides += 1
            continue
        best = max(g["targets"].values(), key=lambda t: (t["votes"], -len(t["text"])))
        merged.append(
            {
                "src": display_src,
                "tgt": best["text"],
                "count": count,
                "origin": "doc",
                "votes": best["votes"],
                "alternatives": len(g["targets"]),
            }
        )
    merged.sort(key=lambda m: -m["count"])
    return merged, dropped_absent, core_overrides


def _apply_review(batch: list[dict], result: list, changes: list[dict]) -> None:
    """Apply one batch's review result to that batch's entries, appending the changes to `changes`."""
    by_src = {norm(str(r.get("src", ""))): r for r in result if isinstance(r, dict)}
    for m in batch:
        r = by_src.get(norm(m["src"]))
        if not r:
            continue
        action = r.get("action", "keep")
        if action == "drop":
            m["dropped"] = True
            changes.append({"src": m["src"], "from": m["tgt"], "action": "drop", "note": r.get("note", "")})
        elif action == "fix" and r.get("tgt") and norm(str(r["tgt"])) != norm(m["tgt"]):
            new_tgt = str(r["tgt"]).strip()
            if suspicious_fix(m["src"], m["tgt"], new_tgt):
                changes.append({"src": m["src"], "from": m["tgt"], "to": new_tgt, "action": "rejected-fix", "note": r.get("note", "")})
                continue
            changes.append({"src": m["src"], "from": m["tgt"], "to": new_tgt, "action": "fix", "note": r.get("note", "")})
            m["tgt"] = new_tgt


def extract_glossary(  # noqa: PLR0913 - keeps the keyword interface the pipeline, CLI and tests call; new code builds a GlossaryJob
    pdf: Path,
    out_csv: Path,
    llm: LLM,
    core_csv: Path | None = None,
    workers: int = 4,
    review: bool = True,
    log=print,
    progress=None,
    pages: list[int] | None = None,
    pages_spec: str | None = None,
    chunk_tokens: int = CHUNK_TOKENS,
    identity: Path | None = None,
    resume=None,
    source_lang: str = "en",
) -> dict:
    """Run pass 0 (see `GlossaryJob.run`)."""
    return GlossaryJob(
        pdf, out_csv, llm, core_csv, workers, review, log, progress, pages, pages_spec, chunk_tokens, identity, resume, source_lang
    ).run()
