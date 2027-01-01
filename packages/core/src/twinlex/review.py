"""OpenAI-compatible proxy sitting between BabelDOC and the LLM provider: drafts a translation, then reviews it before returning.

BabelDOC only talks to an OpenAI-compatible endpoint, so this proxy is both the adapter to every provider the model
gateway reaches and the place for the Vietnamese layer's review pass. For each translation request the proxy gets a draft from
the translation model, then has an "editor" check it for meaning, number, terminology and missing/extra sentence errors.
A guard compares the reviewed text with the SOURCE PARAGRAPH (placeholders, numbers, length ratio); on failure the draft
is returned. Reference entries are returned verbatim without calling the LLM.
"""

import json
import re
import threading
import time
import unicodedata
from collections import Counter
from collections.abc import Callable, Iterable
from contextlib import nullcontext
from dataclasses import dataclass, fields
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import TYPE_CHECKING

import regex

from .cjk import strip_cjk_spaces
from .llm import LLM, REFUSED_CONTENT_CODES, TRUNCATED, LLMError, stops_run
from .memory import TranslationMemory, source_key
from .number_check import missing_numbers
from .polish import repair_ja_output
from .term_match import occurrence, searchable

if TYPE_CHECKING:
    from .merge import BatchMerger

REVIEW_PROMPT = """Bạn là biên tập viên bản dịch kỹ thuật Anh→Việt. Dưới đây là yêu cầu dịch gốc (gồm luật, glossary và đoạn nguồn) và bản dịch nháp.

Soát bản nháp theo thứ tự ưu tiên:
1. Lỗi nghĩa và lỗi chính tả làm đổi nghĩa (ví dụ "dịch máy" thành "dịch máu", số liệu sai, phủ định bị mất, câu bị bỏ sót hoặc thêm vào). Đối chiếu từng câu với đoạn nguồn; nếu bản nháp thiếu câu nào so với nguồn thì dịch bổ sung câu đó vào đúng vị trí, nếu thừa câu thì bỏ.
2. Thuật ngữ phải đúng glossary trong yêu cầu và nhất quán. Mục tham khảo (bắt đầu bằng [số] hoặc tác giả và năm) mà bị dịch sang tiếng Việt cũng là lỗi loại này: trả nó về nguyên văn tiếng Anh của nguồn.
3. KHÔNG sửa văn phong, không đổi cách diễn đạt, không thay từ đồng nghĩa. Chỉ sửa khi có lỗi loại 1 hoặc 2. Nếu không có lỗi loại 1 hoặc 2, chép lại nguyên văn bản nháp.

Luật về tiếng Anh và tiếng Việt:
- CHỈ giữ tiếng Anh với tên riêng, tên mô hình và hệ thống, từ viết tắt, tên tập dữ liệu, tên hội nghị, tên thư viện. Mọi cụm từ thường, kể cả tiêu đề mục ("Model Variations" phải là "Biến thể mô hình"), chú thích hình và bảng, đều ở tiếng Việt. Không đổi một tiêu đề hay cụm từ đã dịch đúng về tiếng Anh.
- Mục trong danh sách tham khảo (tác giả, năm, tên bài, tên tạp chí hoặc hội nghị, số trang, arXiv) giữ nguyên tiếng Anh toàn bộ; không dịch tên bài báo.
Tuyệt đối giữ nguyên mọi placeholder, tag, công thức, trích dẫn, số và dấu chú thích đúng như bản nháp.

Nếu bản nháp đã đúng, chép lại nguyên văn bản nháp. Chỉ in bản dịch cuối cùng: không giải thích, không ghi chú, không thêm câu như "bản nháp đã đúng".

=== YÊU CẦU DỊCH GỐC ===
{request}

=== BẢN NHÁP ===
{draft}
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

BATCH_REVIEW_PROMPT = """Bạn là biên tập viên bản dịch kỹ thuật Anh→Việt. Dưới đây là yêu cầu dịch gốc (luật, glossary, và mảng JSON các đoạn nguồn) và bản dịch nháp dạng mảng JSON cùng id.

Soát từng đoạn theo thứ tự ưu tiên:
1. Lỗi nghĩa và lỗi chính tả làm đổi nghĩa (ví dụ "dịch máy" thành "dịch máu", số liệu sai, phủ định bị mất, câu bị bỏ sót hoặc thêm vào). Đối chiếu từng câu với đoạn nguồn; nếu bản nháp thiếu câu nào so với nguồn thì dịch bổ sung câu đó vào đúng vị trí, nếu thừa câu thì bỏ cùng id.
2. Thuật ngữ phải đúng glossary trong yêu cầu và nhất quán. Mục tham khảo (bắt đầu bằng [số] hoặc tác giả và năm) mà bị dịch sang tiếng Việt cũng là lỗi loại này: trả nó về nguyên văn tiếng Anh của nguồn giữa các đoạn.
3. KHÔNG sửa văn phong, không đổi cách diễn đạt, không thay từ đồng nghĩa. Chỉ sửa khi có lỗi loại 1 hoặc 2. Nếu không có lỗi loại 1 hoặc 2, chép lại nguyên văn bản nháp.

Luật về tiếng Anh và tiếng Việt:
- CHỈ giữ tiếng Anh với tên riêng, tên mô hình và hệ thống, từ viết tắt, tên tập dữ liệu, tên hội nghị, tên thư viện. Mọi cụm từ thường, kể cả tiêu đề mục (layout_label là title hoặc section header; "Model Variations" phải là "Biến thể mô hình"), chú thích hình và bảng, đều ở tiếng Việt. Không đổi một tiêu đề hay cụm từ đã dịch đúng về tiếng Anh.
- Mục trong danh sách tham khảo (tác giả, năm, tên bài, tên tạp chí hoặc hội nghị, số trang, arXiv) giữ nguyên tiếng Anh toàn bộ; không dịch tên bài báo.
Tuyệt đối giữ nguyên mọi placeholder, tag, công thức, trích dẫn, số và dấu chú thích đúng như bản nháp. Không gộp, không tách, không đổi thứ tự đoạn.

Trả về MỘT mảng JSON cùng độ dài và cùng "id", mỗi phần tử {{"id": ..., "output": "bản dịch cuối"}}. Đoạn nào đã đúng thì chép nguyên văn nháp. Không giải thích, không ghi chú, không ```json.

=== YÊU CẦU DỊCH GỐC ===
{request}

=== BẢN NHÁP (JSON) ===
{draft}
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

REVIEW_PROMPT_JA = """Bạn là biên tập viên bản dịch kỹ thuật Nhật→Việt. Dưới đây là yêu cầu dịch gốc (gồm luật, glossary và đoạn nguồn) và bản dịch nháp.

Soát bản nháp theo thứ tự ưu tiên:
1. Lỗi nghĩa và lỗi chính tả làm đổi nghĩa (số liệu sai, phủ định bị mất, chủ ngữ bị hiểu sai do tiếng Nhật hay lược chủ ngữ, câu bị bỏ sót hoặc thêm vào). Đối chiếu từng câu với đoạn nguồn; nếu bản nháp thiếu câu nào so với nguồn thì dịch bổ sung câu đó vào đúng vị trí, nếu thừa câu thì bỏ.
2. Thuật ngữ phải đúng glossary trong yêu cầu và nhất quán. Mục tham khảo (bắt đầu bằng [số] hoặc tác giả và năm) mà bị dịch sang tiếng Việt cũng là lỗi loại này: trả nó về nguyên văn của nguồn.
3. KHÔNG sửa văn phong, không đổi cách diễn đạt, không thay từ đồng nghĩa. Chỉ sửa khi có lỗi loại 1 hoặc 2. Nếu không có lỗi loại 1 hoặc 2, chép lại nguyên văn bản nháp.

Luật về tiếng Nhật và tiếng Việt:
- Tên người, địa danh viết theo romaji (lần đầu có thể kèm chữ gốc trong ngoặc); tên tổ chức, sản phẩm, mô hình giữ dạng Latin chính thức; từ viết tắt, tên tập dữ liệu, tên thư viện giữ nguyên. Mọi cụm từ thường, kể cả tiêu đề mục (như 概要 hay はじめに), chú thích hình và bảng, đều ở tiếng Việt: không đổi một tiêu đề hay cụm từ đã dịch đúng về chữ Nhật. Ví dụ tiếng Nhật được trích để bàn luận trong nguồn thì giữ nguyên chữ Nhật.
- Mục trong danh sách tham khảo (tác giả, năm, tên bài, tên tạp chí hoặc hội nghị, số trang, arXiv) giữ nguyên toàn bộ như nguồn; không dịch tên bài báo.
Tuyệt đối giữ nguyên mọi placeholder, tag, công thức, trích dẫn, số và dấu chú thích đúng như bản nháp.

Nếu bản nháp đã đúng, chép lại nguyên văn bản nháp. Chỉ in bản dịch cuối cùng: không giải thích, không ghi chú, không thêm câu như "bản nháp đã đúng".

=== YÊU CẦU DỊCH GỐC ===
{request}

=== BẢN NHÁP ===
{draft}
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

BATCH_REVIEW_PROMPT_JA = """Bạn là biên tập viên bản dịch kỹ thuật Nhật→Việt. Dưới đây là yêu cầu dịch gốc (luật, glossary, và mảng JSON các đoạn nguồn) và bản dịch nháp dạng mảng JSON cùng id.

Soát từng đoạn theo thứ tự ưu tiên:
1. Lỗi nghĩa và lỗi chính tả làm đổi nghĩa (số liệu sai, phủ định bị mất, chủ ngữ bị hiểu sai do tiếng Nhật hay lược chủ ngữ, câu bị bỏ sót hoặc thêm vào). Đối chiếu từng câu với đoạn nguồn; nếu bản nháp thiếu câu nào so với nguồn thì dịch bổ sung câu đó vào đúng vị trí, nếu thừa câu thì bỏ cùng id.
2. Thuật ngữ phải đúng glossary trong yêu cầu và nhất quán. Mục tham khảo (bắt đầu bằng [số] hoặc tác giả và năm) mà bị dịch sang tiếng Việt cũng là lỗi loại này: trả nó về nguyên văn của nguồn giữa các đoạn.
3. KHÔNG sửa văn phong, không đổi cách diễn đạt, không thay từ đồng nghĩa. Chỉ sửa khi có lỗi loại 1 hoặc 2. Nếu không có lỗi loại 1 hoặc 2, chép lại nguyên văn bản nháp.

Luật về tiếng Nhật và tiếng Việt:
- Tên người, địa danh viết theo romaji (lần đầu có thể kèm chữ gốc trong ngoặc); tên tổ chức, sản phẩm, mô hình giữ dạng Latin chính thức; từ viết tắt, tên tập dữ liệu, tên thư viện giữ nguyên. Mọi cụm từ thường, kể cả tiêu đề mục (layout_label là title hoặc section header; như 概要 hay はじめに), chú thích hình và bảng, đều ở tiếng Việt: không đổi một tiêu đề hay cụm từ đã dịch đúng về chữ Nhật. Ví dụ tiếng Nhật được trích để bàn luận trong nguồn thì giữ nguyên chữ Nhật.
- Mục trong danh sách tham khảo (tác giả, năm, tên bài, tên tạp chí hoặc hội nghị, số trang, arXiv) giữ nguyên toàn bộ như nguồn; không dịch tên bài báo.
Tuyệt đối giữ nguyên mọi placeholder, tag, công thức, trích dẫn, số và dấu chú thích đúng như bản nháp. Không gộp, không tách, không đổi thứ tự đoạn.

Trả về MỘT mảng JSON cùng độ dài và cùng "id", mỗi phần tử {{"id": ..., "output": "bản dịch cuối"}}. Đoạn nào đã đúng thì chép nguyên văn nháp. Không giải thích, không ghi chú, không ```json.

=== YÊU CẦU DỊCH GỐC ===
{request}

=== BẢN NHÁP (JSON) ===
{draft}
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt

REVIEW_PROMPTS = {"en": (REVIEW_PROMPT, BATCH_REVIEW_PROMPT), "ja": (REVIEW_PROMPT_JA, BATCH_REVIEW_PROMPT_JA)}  # (single paragraph, batch)

BATCH_MARKER = "## Here is the input:"
SINGLE_MARKER = "Now translate the following text:"

STRICT_RE = re.compile(r"\{v?\d+\}|\[\[.*?\]\]|%%.*?%%|<[^>]+>")
NUMBER_RE = re.compile(r"\d+(?:[.,]\d+)?")
PLACEHOLDER_RE = re.compile(r"\{v\d+\}")
SEPARATOR_RE = re.compile(r"(?<=\d)[.,](?=\d)")

# Reference entries. BabelDOC sends the ordinal "[1]" as placeholder {v1}, merges several entries into one paragraph, inserts
# <style> tags, and an entry can be cut across a column into a fragment without author names. Detection is by content after
# stripping tags/placeholders:
#   (a) starts with an author list "First Last, First Last, and First Last." / "First Last. 2018."  or
#   (b) has publication-venue markers (arXiv, CoRR, In Proceedings..., pages 12–34, 9(8):1735) and is not body prose.
TAG_RE = re.compile(r"</?style[^>]*>|\{v\d+\}|^\s*\[\d+\]\s*")
NAME = r"[A-ZÀ-Ý][\w\-'’.]*(?:\s+[A-ZÀ-Ý][\w\-'’.]*){0,4}"
AUTHORS_RE = re.compile(rf"^\s*{NAME}(?:,\s*{NAME})*(?:,?\s+and\s+{NAME})?\.\s+(?:(?:19|20)\d\d[a-z]?\.\s+)?[A-Z]")
VENUE_RE = re.compile(
    r"arXiv|CoRR|\bIn\s+(?:Proceedings|Proc\.|Advances|International|Conference|Workshop|Association|ICLR|ICML|NIPS|NeurIPS|ACL|EMNLP|NAACL|CVPR)|\bpages?\s+\d+\s*[–-]\s*\d+|\b\d+\(\d+\):\d+"
)
YEAR_RE = re.compile(r"\b(?:19|20)\d\d\b")
BODY_RE = re.compile(r"\b(?:we|our|this paper|this work|these|which|that|can|is|are)\b", re.I)

# Japanese: years are written "2023年" glued to the text, so `\b` is not used; Han and kana have no word boundaries
JA_YEAR_RE = re.compile(r"(?<!\d)(?:19|20)\d\d(?!\d)")
JA_VOLPAGE_RE = re.compile(r"[\d０-９]+\s*[巻号頁]|第\s*[\d０-９]+\s*[巻号]|(?<![A-Za-z])(?:pp?|vol|no)\.\s*\d", re.I)
JA_LATIN_VOLPAGE_RE = re.compile(r"(?<![A-Za-z])(pp?|vol|no)\.\s*\d", re.I)
JA_AUTHORS_RE = regex.compile(
    r"^\s*(?:[\p{Han}\p{Hiragana}\p{Katakana}・ー]{2,10}\s*[、,，・]\s*){0,6}[\p{Han}\p{Hiragana}\p{Katakana}・ー]{2,10}\s*[（(]\s*(?:19|20)\d\d"
)
LATIN_AUTHOR_YEAR_RE = re.compile(
    r"^\s*[A-Z][\w'’\-]+,\s+[A-Z][\w'’.\-]*(?:\s+[A-Z][\w'’.\-]*){0,2}(?:,|\s+and\b|\s+et al\.?)[^()]{0,250}\((?:19|20)\d\d[a-z]?\)"
)  # "Abadi, Martin, ... and Li Zhang (2016)"
JA_BODY_RE = re.compile(r"本研究|本稿|本論文|我々|私たち|である|であり|します|している|された|ことが|示した|提案")
JA_ENTRY_NUMBER_RE = re.compile(
    r"^\s*(?:\{v\d+\}|[\[［]\s*[\d０-９]+\s*[\]］])"
)  # "[12]" at the start of an entry (BabelDOC sends this number as placeholder {vN})
REGION_MIN_CHARS = 20  # shorter paragraphs are not reliable enough to count as inside the references section


def _nospace(text: str) -> str:
    return re.sub(r"\s+", "", text)


def is_ja_reference_entry(text: str, plain: str, region: str | None) -> bool:
    """A Japanese paragraph is a reference entry when (1) it lies in the section after the document's own 参考文献/引用文献/文献 heading
    (`region`: that section's text with whitespace removed; a body paragraph never matches), or (2) it has a year and at least two strong
    signals: an author list with a year, 巻/号/pp./Vol., or a Latin conference or venue name. 「」 quotes are not a signal (body text also
    quotes example sentences)."""
    squeezed = _nospace(plain)
    if region and len(squeezed) >= REGION_MIN_CHARS and squeezed in region and (JA_YEAR_RE.search(plain) or JA_ENTRY_NUMBER_RE.match(text)):
        return True  # footnotes after the heading in the text stream have no year or ordinal, so they are not taken as references
    if not JA_YEAR_RE.search(plain) or len(JA_BODY_RE.findall(plain)) >= 2:
        return False
    signals = sum(
        bool(x)
        for x in (
            JA_AUTHORS_RE.match(plain) or LATIN_AUTHOR_YEAR_RE.match(plain) or AUTHORS_RE.match(plain),
            JA_VOLPAGE_RE.search(plain),
            VENUE_RE.search(plain),
        )
    )
    # IEICE style "著者, “title,” journal, vol.30, no.2, pp.273–274, 2023.": two of the three markers vol./no./pp. are the second signal
    signals += len({m.group(1).lower() for m in JA_LATIN_VOLPAGE_RE.finditer(plain)}) >= 2
    return signals >= 2


def is_reference_entry(text: str, source_lang: str = "en", region: str | None = None) -> bool:
    plain = TAG_RE.sub("", text).strip()
    if source_lang == "ja":
        return is_ja_reference_entry(text, plain, region)
    if not YEAR_RE.search(plain):
        return False
    if AUTHORS_RE.match(plain):
        return True
    return VENUE_RE.search(plain) is not None and len(BODY_RE.findall(plain)) <= 1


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
    return value if isinstance(value, list) else None


def acceptable(source_text: str, draft_text: str, edited_text: str, source_lang: str = "en") -> str | None:
    """None if the reviewed text is acceptable, otherwise the rejection reason. Compares with the SOURCE PARAGRAPH, because the draft may
    contain the very error to fix.

    Japanese: full-width (４) and ordinary (4) digits count as the same (NFKC); length is compared with the DRAFT, not the source, because
    Vietnamese text is 1.8 to 2.4 times as long as Japanese (measured in the spike), so a 0.5–1.7 threshold against the source blocks
    nearly all correct edits; against the source only the 0.5 lower bound remains, to block empty edits."""
    ja = source_lang == "ja"
    fold = (lambda s: unicodedata.normalize("NFKC", s)) if ja else (lambda s: s)
    if sorted(STRICT_RE.findall(edited_text)) != sorted(STRICT_RE.findall(draft_text)):
        return "placeholder"
    src_numbers = sorted(NUMBER_RE.findall(fold(source_text))) if source_text else None
    if src_numbers is not None and sorted(NUMBER_RE.findall(fold(edited_text))) != src_numbers:
        if sorted(NUMBER_RE.findall(fold(draft_text))) == src_numbers:  # the draft had the right numbers, the review broke them
            return "numbers"
    if ja and draft_text:
        ratio = len(edited_text) / max(1, len(draft_text))
        if ratio < 0.5 or ratio > 1.7:
            return f"length ratio {ratio:.2f} vs draft"
        if source_text and len(edited_text) < 0.5 * len(source_text):
            return f"length ratio {len(edited_text) / len(source_text):.2f} vs source"
        return None
    base = source_text or draft_text
    ratio = len(edited_text) / max(1, len(base))
    if ratio < 0.5 or ratio > 1.7:
        return f"length ratio {ratio:.2f} vs source"
    return None


def override_problem(source: str | None, text: str) -> str | None:
    """Guard for manual edits: None if usable, otherwise the reason.

    Placeholders and tags (`{v1}`, `<style id='2'>`) must stay exactly as in the source, because BabelDOC uses them to rebuild formulas
    and text styles. Numbers must keep their digits (decimal or thousands separators may change freely: 3.5 or 3,5; full-width digits
    such as ４ count as 4)."""
    if not text.strip():
        return "bản dịch rỗng"
    if source is None:
        return None
    if sorted(STRICT_RE.findall(text)) != sorted(STRICT_RE.findall(source)):
        return "placeholder hoặc thẻ khác chữ nguồn"
    digits = lambda s: sorted(SEPARATOR_RE.sub("", n) for n in NUMBER_RE.findall(unicodedata.normalize("NFKC", STRICT_RE.sub(" ", s))))  # noqa: E731  NFKC: ４章 and "Chương 4" are the same number
    if digits(text) != digits(source):
        return "số khác chữ nguồn"
    return None


def source_of_single(request_text: str) -> str:
    return request_text.split(SINGLE_MARKER, 1)[1].strip() if SINGLE_MARKER in request_text else ""


def sources_of_batch(request_text: str) -> dict[str, str]:
    if BATCH_MARKER not in request_text:
        return {}
    items = parse_json_array(request_text.split(BATCH_MARKER, 1)[1]) or []
    return {str(it.get("id")): str(it.get("input", "")) for it in items if isinstance(it, dict)}


def request_kind(request_text: str) -> str | None:
    """'single' for the one-paragraph template, 'batch' for the multi-paragraph JSON array template, None if not a translation request."""
    if BATCH_MARKER in request_text:
        return "batch"
    if SINGLE_MARKER in request_text:
        return "single"
    return None


def is_connectivity_probe(request_text: str) -> bool:
    """pdf2zh_next's connectivity probe: translating exactly "Hello" with the "machine translation engine" template."""
    return "machine translation engine" in request_text and request_text.rstrip().endswith("Hello")


def split_batch(request_text: str) -> tuple[str, list[dict], str] | None:
    """Split a batch request's text into (text before the array, the items, text after the array); None if the array cannot be read."""
    if BATCH_MARKER not in request_text:
        return None
    head, rest = request_text.split(BATCH_MARKER, 1)
    body = rest.lstrip()
    try:
        items, end = json.JSONDecoder().raw_decode(body)
    except json.JSONDecodeError:
        return None
    if not isinstance(items, list) or not all(isinstance(it, dict) and "id" in it for it in items):
        return None
    return head + BATCH_MARKER + rest[: len(rest) - len(body)], items, body[end:]


def _with_batch_items(messages: list[dict], items: list[dict]) -> list[dict]:
    """A copy of `messages` in which the batch input array (in the message holding BATCH_MARKER) contains only `items`."""
    out = []
    for m in messages:
        content = str(m.get("content", ""))
        parts = split_batch(content)
        if parts is not None:
            head, _, tail = parts
            m = {**m, "content": head + json.dumps(items, ensure_ascii=False, indent=1) + tail}
        out.append(m)
    return out


GLOSSARY_HEADER = "| Source Term | Target Term |\n|-------------|-------------|\n"
GLOSSARY_ROW_RE = re.compile(r"^\|\s*(.+?)\s*\|\s*(.+?)\s*\|\s*$", re.M)
GLOSSARY_END_RE = re.compile(r"^(?!\|)", re.M)  # the first line after the rows of a table
# The rules BabelDOC puts in a request that has glossary rows, a batch and a single paragraph
BATCH_GLOSSARY_RULE = (
    "## Glossary\nIf a glossary is provided:\n- Always use the exact target term.\n- Apply glossary items even inside tags or when broken "
    "by hyphens/line breaks.\n- If glossary does NOT include a term, translate it naturally.\n\n"
)
GLOSSARY_RULE = (
    "## Glossary\n\nAlways use the glossary's **Target Term** for any occurrence of its **Source Term** (including variants, inside tags, "
    "or broken across lines).\n\nUnlisted terms are translated naturally.\n\n"
)
OUTPUT_FORMAT = "\n## Output Format\n"


def with_glossary_terms(content: str, terms: dict[str, str]) -> str:
    """The message `content` with a glossary row for every term of `terms` that occurs in its source paragraphs by the rule of
    `term_match`, like everywhere else in the core.

    BabelDOC only finds a term that stands on its own: no plural ("translation models" for "translation model"), no term that a Japanese
    line break cuts in two. It writes its rows as a Markdown table (`| Source Term | Target Term |`): batches under `## Glossary Tables`,
    single requests under `## Glossary`; when it finds no term there is no section."""
    parts = split_batch(content)
    if parts is not None:
        source = "\n".join(str(it.get("input", "")) for it in parts[1])
    else:
        source = source_of_single(content)
    if not source:
        return content
    text = searchable(source)
    marker = BATCH_MARKER if parts is not None else SINGLE_MARKER
    head, rest = content.split(marker, 1)
    present = {s.lower() for s, _ in GLOSSARY_ROW_RE.findall(head)}
    missing = {s: t for s, t in terms.items() if s.lower() not in present and occurrence(s, text)}
    if not missing:
        return content
    if GLOSSARY_HEADER in head:
        before, table = head.split(GLOSSARY_HEADER, 1)
        end = GLOSSARY_END_RE.search(table)
        old = GLOSSARY_ROW_RE.findall(table[: end.start()] if end else table)
        head = before + GLOSSARY_HEADER + _rows([*old, *missing.items()]) + (table[end.start() :] if end else "")
    elif parts is not None:
        head = head.replace(OUTPUT_FORMAT, BATCH_GLOSSARY_RULE + OUTPUT_FORMAT, 1)
        head = head.removesuffix("\n\n") + f"## Glossary Tables\n\n### Glossary: run\n\n{GLOSSARY_HEADER}{_rows(missing.items())}\n\n"
    else:
        block = f"{GLOSSARY_RULE}### Glossary: run\n\n{GLOSSARY_HEADER}{_rows(missing.items())}\n\n"
        anchor = next((a for a in ("## Context / Hints", "## Output") if a in head), None)
        head = head.replace(anchor, block + anchor, 1) if anchor else head + block
    return head + marker + rest


def _rows(terms: Iterable[tuple[str, str]]) -> str:
    return "".join(f"| {s} | {t} |\n" for s, t in sorted(terms))  # BabelDOC's order


def cjk_message(content: str) -> str:
    """The text sent to the LLM for one message with a Japanese source: removes stray spaces between two CJK characters in the source
    paragraphs (the `input` values of a batch's JSON array, or the text after SINGLE_MARKER in a single request).
    Only what is sent is changed: memory keys, `review.jsonl` and the paragraph map still follow the text BabelDOC sent."""
    parts = split_batch(content)
    if parts is not None:
        head, items, tail = parts
        items = [{**it, "input": strip_cjk_spaces(str(it["input"]))} if "input" in it else it for it in items]
        return head + json.dumps(items, ensure_ascii=False, indent=2) + tail
    if SINGLE_MARKER in content:
        head, source = content.split(SINGLE_MARKER, 1)
        return head + SINGLE_MARKER + strip_cjk_spaces(source)
    return content


@dataclass
class ProxyConfig:
    """Parameters for building a `ProxyState` (see `ProxyState.from_config`); each field means the same-named `ProxyState` parameter."""

    llm: LLM
    review_llm: LLM | None = None
    review: bool = True
    log_path: str | Path | None = None
    dump_path: str | Path | None = None
    memory: TranslationMemory | None = None
    overrides: dict[str, str] | None = None
    replay: bool = False
    token: str | None = None
    resume: object | None = None  # ResumeStore
    run_id: str | None = None
    source_lang: str = "en"
    glossary_terms: dict[str, str] | None = None
    reference_region: str | None = None


class ProxyState:
    """Proxy state: models, translation memory, user edits and counters.

    `lookup(key)` is the single lookup for every path (BabelDOC, image pages, contents pages): user edits (`overrides`) always win;
    translation memory is used only when `replay` is on (rebuild); only otherwise is the LLM called. When
    `token` is not None, every request must carry `Authorization: Bearer <token>`.

    `resume` (ResumeStore) is the partial output of a previous run with the same fingerprint that failed or was cancelled: it is looked up
    after edits and translation memory, even without `replay`, and every new translation is appended to it together with the paragraph's
    changed/rejected lines. For a paragraph taken from the partial output, its saved review lines are written again to `review.jsonl`
    under this run's `run_id` (once per paragraph), so the Report ("Báo cáo") does not lose the review of the interrupted run; the counters
    (reviewed_items, changed_items, `items` lines) count only what this run actually reviewed. `run_id` is written to every line of
    `review.jsonl`.

    `stop_error` is the first error after which no call can succeed any more (`llm.stops_run`). From then on every request is refused
    without calling the model, and `on_stop` has told the translate step to end BabelDOC, which would otherwise leave the remaining
    paragraphs in English and finish as if nothing had happened."""

    def __init__(  # noqa: PLR0913 - keeps the keyword interface that the tests and the pipeline call; new code uses from_config
        self,
        llm: LLM,
        review_llm: LLM | None = None,
        review: bool = True,
        log_path=None,
        dump_path=None,
        memory: TranslationMemory | None = None,
        overrides: dict[str, str] | None = None,
        replay: bool = False,
        token: str | None = None,
        resume=None,
        run_id: str | None = None,
        source_lang: str = "en",
        glossary_terms: dict[str, str] | None = None,
        reference_region: str | None = None,
    ):
        self.llm = llm
        self.source_lang = source_lang
        self.glossary_terms = glossary_terms or {}  # put into the requests where BabelDOC misses them (`with_glossary_terms`)
        self.reference_region = reference_region  # Japanese source: unspaced text after the 参考文献 heading, to detect references
        self.review_llm = review_llm or llm
        self.review = review
        self.log_path = log_path
        self.dump = open(dump_path, "a", encoding="utf-8") if dump_path else None
        self.lock = threading.Lock()
        self.memory = memory if memory is not None else TranslationMemory()
        self.overrides = overrides or {}
        self.replay = replay
        self.token = token
        self.resume = resume
        self.run_id = run_id
        self.merger: BatchMerger | None = None  # set by the translate step: puts batches that wait together into one LLM call
        self.stop_error: LLMError | None = None
        self.on_stop: Callable[[], None] | None = None  # called once, from the thread of the failed call
        self.unanswered: dict[str, tuple[str, LLMError]] = {}  # source_key -> (source, last error) of a failed request, see `failure`
        self.last_error: LLMError | None = None  # of the newest call; None once a call succeeds
        self.answered = False  # some call succeeded
        self.model_works = False  # the draft model answered earlier in this run, before the proxy existed (pass 0)
        self.rejected: dict[str, str] = {}  # source_key -> reason the guard rejected the edit
        self._pending_reviews: dict[str, list[dict]] = {}  # source_key -> review lines not yet in the partial output (awaiting remember)
        self._replayed: set[str] = set()  # source_keys whose review lines from the partial output were rewritten in this run
        # reviewed, rejected: counted per request (batch); changed, reviewed_items, changed_items: counted per paragraph
        self.stats = {
            "requests": 0,
            "reviewed": 0,
            "changed": 0,
            "rejected": 0,
            "passthrough": 0,
            "errors": 0,
            "override": 0,
            "memory": 0,
            "resume": 0,
            "llm_items": 0,
            "reviewed_items": 0,
            "changed_items": 0,
        }

    @classmethod
    def from_config(cls, config: "ProxyConfig") -> "ProxyState":
        """Build from a `ProxyConfig` (the same parameters as `__init__`, as fields)."""
        return cls(**{f.name: getattr(config, f.name) for f in fields(config)})

    def complete(self, llm: LLM, messages: list[dict], **params) -> tuple[str, dict]:
        """`llm.complete`, unless the run is stopped. Every model call of the translate steps goes through here."""
        if self.stop_error is not None:
            raise self.stop_error
        try:
            answer = llm.complete(messages, **params)
        except LLMError as e:
            self.last_error = e
            if e.code == TRUNCATED:
                self.bump("truncated")
            if stops_run(e):
                with self.lock:
                    first = self.stop_error is None
                    self.stop_error = self.stop_error or e
                if first and self.on_stop is not None:
                    self.on_stop()
            raise
        self.last_error, self.answered = None, True
        return answer

    def fail(self, sources: Iterable[str], error: LLMError) -> None:
        """Records paragraphs whose request failed: BabelDOC leaves them in the source language."""
        with self.lock:
            for source in sources:
                self.unanswered.pop(source_key(source), None)  # the newest error goes last
                self.unanswered[source_key(source)] = source, error

    def failure(self) -> LLMError | None:
        """The error of a run whose paragraphs are partly untranslated because requests failed; None when there are none.

        A paragraph that a later request translated does not count (BabelDOC asks again), nor one the provider refused for its content
        (`bad_request`) or could only answer in part (`truncated`): asking again would end the same way, so the document could never be
        finished. But when nothing at all was translated, now or by an earlier run, that is about the model, not about the content."""
        with self.lock:
            failed = list(self.unanswered.items())
        left = [e for key, (source, e) in failed if self.memory.get(key) is None and self._known(source) is None]
        nothing = not self.answered and not (self.resume is not None and len(self.resume))
        counted = left if nothing else [e for e in left if e.code not in REFUSED_CONTENT_CODES]
        if not counted:
            return None
        return LLMError(
            f"{len(counted)} đoạn chưa dịch được vì request tới nhà cung cấp bị lỗi: {counted[-1]}", counted[-1].code or "internal"
        )

    def lookup(self, key: str, source_text: str | None = None) -> tuple[str, str] | None:
        """(translation, origin) if there is an edit, (with `replay`) a translation-memory hit, or partial output; origin is "override",
        "memory" or "resume".

        An edit is used only if it passes the guard (placeholders, numbers) against `source_text`; otherwise it is recorded in `rejected`
        and treated as absent."""
        if key in self.overrides:
            reason = override_problem(source_text, self.overrides[key])
            if not reason:
                return self.overrides[key], "override"
            self.rejected.setdefault(key, reason)
        if self.replay:
            hit = self.memory.get(key)
            if hit is not None:
                return hit, "memory"
        if self.resume is not None:
            hit = self.resume.get(key)
            if hit is not None:
                self._replay_reviews(key)
                return hit, "resume"
        return None

    def _known(self, source: str) -> tuple[str, str] | None:
        """The answer for a paragraph that needs no LLM call: what `lookup` finds, or the paragraph itself (origin "reference") when it is a
        reference entry, which stays as in the source."""
        hit = self.lookup(source_key(source), source.strip())
        if hit is None and source.strip() and is_reference_entry(source, self.source_lang, self.reference_region):
            self.remember(source, source.strip())
            return source.strip(), "reference"
        return hit

    def remember(self, source: str, final: str) -> None:
        key = source_key(source)
        self.memory.put(key, source.strip(), final)
        if self.resume is not None:
            with self.lock:
                reviews = self._pending_reviews.pop(key, None)
            self.resume.put(key, source.strip(), final, reviews=reviews)

    def log(self, record: dict):
        """Write one line to review.jsonl. A paragraph's line (with source_key) is held for the partial output until it is done."""
        key = record.get("source_key")
        if self.resume is not None and isinstance(key, str):
            with self.lock:
                self._pending_reviews.setdefault(key, []).append(dict(record))
        self._write_log(record)

    def _write_log(self, record: dict) -> None:
        """Line shape: packages/contracts/schema/review.schema.json. Built by hand, not via `contracts_io.dump`: the `proxy` command runs
        without a `run_id` (writes null, while the schema requires a string on changed/rejected lines), and lines replayed from the
        partial output are written verbatim."""
        if not self.log_path:
            return
        line = json.dumps({**record, "run_id": self.run_id}, ensure_ascii=False)
        with self.lock:
            with open(self.log_path, "a", encoding="utf-8") as f:
                f.write(line + "\n")

    def _replay_reviews(self, key: str) -> None:
        """Rewrite the saved review lines of a paragraph taken from the partial output, under this run's run_id; once per paragraph even if
        it is looked up several times."""
        assert self.resume is not None
        with self.lock:
            if key in self._replayed:
                return
            self._replayed.add(key)
        for record in self.resume.reviews(key):
            self._write_log(record)

    def bump(self, key: str, n: int = 1):
        with self.lock:
            self.stats[key] = self.stats.get(key, 0) + n  # new keys (placeholder_retries, reference) only appear when used

    def review_batch(self, request_text: str, draft: str, llm_request: str | None = None) -> tuple[str, str]:
        """Review a multi-paragraph JSON array. Returns (final JSON, status): kept | changed:N | rejected.

        `request_text` is the text BabelDOC sent (keys, the guard's source); `llm_request` is the normalized text sent to the reviewer
        (defaults to `request_text`)."""
        draft_items = parse_json_array(draft)
        if not draft_items or not all(isinstance(it, dict) and "id" in it and "output" in it for it in draft_items):
            return draft, "rejected"
        prompt = REVIEW_PROMPTS[self.source_lang][1].format(
            request=llm_request or request_text, draft=json.dumps(draft_items, ensure_ascii=False, indent=1)
        )
        edited_items = parse_json_array(self.complete(self.review_llm, [{"role": "user", "content": prompt}])[0])
        if not edited_items:
            return draft, "rejected"
        edited_by_id = {str(it.get("id")): str(it.get("output", "")) for it in edited_items if isinstance(it, dict)}
        sources = sources_of_batch(request_text)
        self.bump("reviewed_items", len(draft_items))
        final_items, changed, outcomes = [], 0, []
        for it in draft_items:
            d = str(it["output"])
            src = sources.get(str(it["id"]), "")
            if src and is_reference_entry(src, self.source_lang, self.reference_region):
                if d.strip() != src.strip():
                    self.log(
                        {
                            "ts": time.time(),
                            "status": "changed",
                            "reason": "reference kept verbatim",
                            "source_key": source_key(src),
                            "draft": d,
                            "final": src,
                        }
                    )
                    changed += 1
                final_items.append({"id": it["id"], "output": src})
                continue
            e = edited_by_id.get(str(it["id"]), "").strip()
            outcome = {"src_chars": len(src), "has_digit": bool(NUMBER_RE.search(STRICT_RE.sub(" ", src))), "changed": False}
            outcomes.append(outcome)
            if e and e != d.strip():
                reason = acceptable(src, d, e, self.source_lang)
                if reason is None:
                    final_items.append({"id": it["id"], "output": e})
                    changed += 1
                    outcome["changed"] = True
                    self.log(
                        {
                            "ts": time.time(),
                            "status": "changed",
                            "source_key": source_key(src),
                            "draft": d,
                            "final": e,
                            "src_chars": len(src),
                        }
                    )
                    continue
                self.log(
                    {"ts": time.time(), "status": "rejected", "reason": reason, "source_key": source_key(src), "draft": d, "edited": e}
                )
            final_items.append({"id": it["id"], "output": d})
        self.log(
            {"ts": time.time(), "status": "items", "items": outcomes}
        )  # every reviewed paragraph, unchanged ones included: data for choosing a selective review rule
        self.bump("changed_items", changed)
        if changed == 0:
            return draft, "kept"
        return json.dumps(final_items, ensure_ascii=False), f"changed:{changed}"

    def review_single(self, request_text: str, draft: str, llm_request: str | None = None) -> tuple[str, str]:
        """Returns (final text, status): kept | changed | rejected. `llm_request`: as in `review_batch`."""
        src = source_of_single(request_text)
        if src and is_reference_entry(src, self.source_lang, self.reference_region):
            self.bump("reviewed_items")
            if draft.strip() == src.strip():
                return draft, "kept"
            self.bump("changed_items")
            self.log(
                {
                    "ts": time.time(),
                    "status": "changed",
                    "reason": "reference kept verbatim",
                    "source_key": source_key(src),
                    "draft": draft,
                    "final": src,
                }
            )
            return src, "changed"
        edited = self.complete(
            self.review_llm,
            [{"role": "user", "content": REVIEW_PROMPTS[self.source_lang][0].format(request=llm_request or request_text, draft=draft)}],
        )[0].strip()
        self.bump("reviewed_items")
        if not edited or edited == draft.strip():
            return draft, "kept"
        reason = acceptable(src, draft, edited, self.source_lang)
        if reason:
            self.log(
                {"ts": time.time(), "status": "rejected", "reason": reason, "source_key": source_key(src), "draft": draft, "edited": edited}
            )
            return draft, "rejected"
        self.bump("changed_items")
        self.log(
            {"ts": time.time(), "status": "changed", "source_key": source_key(src), "draft": draft, "final": edited, "src_chars": len(src)}
        )
        return edited, "changed"

    def _draft_and_review(self, messages: list[dict], req: dict, request_text: str, kind: str | None) -> tuple[str, str, dict]:
        """Call the LLM for a draft, then review it. Returns (final text, status, usage). Raises LLMError if the provider fails."""
        llm_messages, llm_request = messages, None
        if self.source_lang == "ja" and kind:  # only the text sent to the LLM is normalized; keys and guards below still use `request_text`
            llm_messages = [{**m, "content": cjk_message(str(m.get("content", "")))} for m in messages]
            llm_request = "\n\n".join(str(m.get("content", "")) for m in llm_messages)
        draft, usage = self.complete(
            self.llm, llm_messages, temperature=req.get("temperature") or 0.0, max_tokens=req.get("max_tokens"), top_p=req.get("top_p")
        )
        if kind and draft.strip():
            draft, usage = self._retranslate_faulty(llm_messages, req, kind, llm_request or request_text, draft, usage)
        final, status = draft, "passthrough"
        if self.review and draft.strip() and kind:
            try:
                final, status = (
                    self.review_batch(request_text, draft, llm_request)
                    if kind == "batch"
                    else self.review_single(request_text, draft, llm_request)
                )
            except Exception as e:  # noqa: BLE001 - a review-pass failure must not break the translation
                if stops_run(e):
                    raise
                final, status = draft, f"review_error: {e}"
            self.bump("reviewed")
            if status.startswith("changed"):
                self.bump("changed", int(status.split(":")[1]) if ":" in status else 1)
            elif status == "rejected":
                self.bump("rejected")
        else:
            self.bump("passthrough")
        if self.source_lang == "ja" and kind and final.strip():
            final = self._polish(request_text, final, kind)
        if self.dump is not None:
            sources = sources_of_batch(request_text) if kind == "batch" else source_of_single(request_text)
            with self.lock:
                self.dump.write(
                    json.dumps(
                        {"ts": time.time(), "kind": kind, "status": status, "sources": sources, "draft": draft, "final": final},
                        ensure_ascii=False,
                    )
                    + "\n"
                )
                self.dump.flush()
        return final, status, usage

    def translate_batch(self, messages: list[dict], req: dict, request_text: str) -> tuple[str, str, dict]:
        return self._draft_and_review(messages, req, request_text, "batch")

    def _faults(self, src: str, out: str) -> tuple[list[str], list[str]]:
        """(lost {vN} placeholders, numbers of the source the translation no longer has) of one paragraph. Numbers are compared only when
        the review pass is off: with it on, the reviewer and `acceptable` look after them."""
        lost = sorted((Counter(PLACEHOLDER_RE.findall(src)) - Counter(PLACEHOLDER_RE.findall(out))).elements())
        if self.review or is_reference_entry(src, self.source_lang, self.reference_region):
            return lost, []
        if self.source_lang == "ja":  # what `_polish` repairs by itself needs no second call
            out = repair_ja_output(src, out)[0]
        return lost, missing_numbers(src, out, self.source_lang)

    def _retranslate_faulty(self, messages: list[dict], req: dict, kind: str, llm_text: str, draft: str, usage: dict) -> tuple[str, dict]:
        """The model sometimes drops {vN} placeholders (exponents, formulas, footnote marks, even the digits of "2.1"), and that text
        vanishes from the translation, or gets a number wrong ("2500万" as "2500 triệu"). Retranslate just those paragraphs, once, with a
        reminder. The new version of a paragraph is accepted only if it has all placeholders and, where a number was the fault, every
        number."""

        def ask(msgs: list[dict], faults: list[tuple[list[str], list[str]]]) -> tuple[str, dict]:
            lost = sorted({p for found, _ in faults for p in found})
            numbers = list(dict.fromkeys(n for _, found in faults for n in found))
            note = ""
            if lost:
                note += (
                    "\n\nLƯU Ý: lần dịch trước làm mất placeholder "
                    + ", ".join(lost)
                    + ". Giữ nguyên MỌI placeholder dạng {vN} và thẻ <style> của nguồn, đúng chỗ tương ứng trong câu dịch."
                )
            if numbers:
                note += (
                    "\n\nLƯU Ý: lần dịch trước làm sai hoặc mất các số sau của nguồn: "
                    + "; ".join(numbers)
                    + ". Giữ đúng giá trị của MỌI số, kể cả khi đổi đơn vị"
                    + (" (万 là mười nghìn, 億 là một trăm triệu)." if self.source_lang == "ja" else ".")
                )
            msgs = [*msgs[:-1], {**msgs[-1], "content": str(msgs[-1].get("content", "")) + note}]
            return self.complete(
                self.llm, msgs, temperature=req.get("temperature") or 0.0, max_tokens=req.get("max_tokens"), top_p=req.get("top_p")
            )

        def total(a: dict, b: dict) -> dict:
            return {
                **a,
                "prompt_tokens": a["prompt_tokens"] + b["prompt_tokens"],
                "completion_tokens": a["completion_tokens"] + b["completion_tokens"],
            }

        def count(faults: list[tuple[list[str], list[str]]]) -> None:
            for key, n in (("placeholder_retries", sum(bool(f[0]) for f in faults)), ("number_retries", sum(bool(f[1]) for f in faults))):
                if n:
                    self.bump(key, n)

        def better(src: str, old: str, new: str, fault: tuple[list[str], list[str]]) -> str:
            lost, numbers = self._faults(src, new)
            if lost or len(numbers) > (len(fault[1]) if fault[0] else 0):  # no new wrong number; a number retry has to fix them all
                return old
            if fault[1] and not numbers:
                self.bump("number_fixed")
                self.log(
                    {
                        "ts": time.time(),
                        "status": "changed",
                        "reason": "retranslated, numbers differed from source: " + "; ".join(fault[1]),
                        "source_key": source_key(src),
                        "draft": old,
                        "final": new,
                        "src_chars": len(src),
                    }
                )
            return new

        try:
            if kind == "single":
                src = source_of_single(llm_text)
                fault = self._faults(src, draft)
                if not any(fault):
                    return draft, usage
                count([fault])
                retry, u2 = ask(messages, [fault])
                return better(src, draft, retry, fault), total(usage, u2)
            items, parts = parse_json_array(draft), split_batch(llm_text)
            if not parts or not items or not all(isinstance(it, dict) and "id" in it and "output" in it for it in items):
                return draft, usage
            sources = sources_of_batch(llm_text)
            faults = {str(it["id"]): self._faults(sources.get(str(it["id"]), ""), str(it["output"])) for it in items}
            faults = {k: v for k, v in faults.items() if any(v)}
            if not faults:
                return draft, usage
            count(list(faults.values()))
            retry_items = [it for it in parts[1] if str(it["id"]) in faults]
            retry, u2 = ask(_with_batch_items(messages, retry_items), list(faults.values()))
            fixed = {
                str(it["id"]): str(it["output"])
                for it in (parse_json_array(retry) or [])
                if isinstance(it, dict) and "id" in it and "output" in it
            }
            merged = []
            for it in items:
                key = str(it["id"])
                if key in faults and key in fixed:
                    it = {**it, "output": better(sources.get(key, ""), str(it["output"]), fixed[key], faults[key])}
                merged.append(it)
            return json.dumps(merged, ensure_ascii=False), total(usage, u2)
        except LLMError as e:
            if stops_run(e):  # the paragraph is translated again by the next run, not kept without its placeholders
                raise
            return draft, usage  # if the reminder call fails, keep the first draft

    def _polish(self, request_text: str, final: str, kind: str) -> str:
        """Fix recurring errors of translations from a Japanese source (changed decimals, missing spaces around numbers); logs each fix."""

        def fix(src: str, out: str) -> str:
            if not src or out.strip() == src.strip():  # reference entries are kept verbatim
                return out
            fixed, reasons = repair_ja_output(src, out)
            if reasons:
                self.log(
                    {
                        "ts": time.time(),
                        "status": "changed",
                        "reason": "; ".join(reasons),
                        "source_key": source_key(src),
                        "draft": out,
                        "final": fixed,
                        "src_chars": len(src),
                    }
                )
            return fixed

        if kind != "batch":
            return fix(source_of_single(request_text), final)
        items = parse_json_array(final)
        if not items or not all(isinstance(it, dict) and "id" in it and "output" in it for it in items):
            return final
        sources = sources_of_batch(request_text)
        fixed_items = [{**it, "output": fix(sources.get(str(it["id"]), ""), str(it["output"]))} for it in items]
        return json.dumps(fixed_items, ensure_ascii=False) if fixed_items != items else final

    def _answer(self, final: str, status: str, usage: dict) -> tuple[int, dict]:
        return 200, {
            "id": f"chatcmpl-proxy-{self.stats['requests']}",
            "object": "chat.completion",
            "created": int(time.time()),
            "model": self.llm.model,
            "choices": [{"index": 0, "message": {"role": "assistant", "content": final}, "finish_reason": "stop"}],
            "usage": {**usage, "total_tokens": usage["prompt_tokens"] + usage["completion_tokens"]},
            "vilayer": {"review": status},
        }

    def _handle_single(self, messages: list[dict], req: dict, request_text: str) -> tuple[int, dict]:
        source = source_of_single(request_text)
        hit = self._known(source)
        zero = {"prompt_tokens": 0, "completion_tokens": 0}
        if hit:
            self.bump(hit[1])
            return self._answer(hit[0], hit[1], zero)
        self.bump("llm_items")
        with self.merger.slots if self.merger is not None else nullcontext():  # BabelDOC has more requests waiting than calls may run
            final, status, usage = self._draft_and_review(messages, req, request_text, "single")
        self.remember(source, final)
        return self._answer(final, status, usage)

    def _handle_batch(self, messages: list[dict], req: dict, request_text: str) -> tuple[int, dict]:
        """Batch request: paragraphs with an edit or a memory hit are answered directly; only the remaining ones are sent to the LLM."""
        zero = {"prompt_tokens": 0, "completion_tokens": 0}
        parts = split_batch(request_text)
        if parts is None:  # array unreadable: take the old path, without memory
            self.bump("llm_items")
            final, status, usage = self._draft_and_review(messages, req, request_text, "batch")
            return self._answer(final, status, usage)
        _, items, _ = parts
        resolved: dict[str, str] = {}
        for it in items:
            hit = self._known(str(it.get("input", "")))
            if hit:
                resolved[str(it["id"])] = hit[0]
                self.bump(hit[1])
        missing = [it for it in items if str(it["id"]) not in resolved]
        if not missing:
            return self._answer(
                json.dumps([{"id": it["id"], "output": resolved[str(it["id"])]} for it in items], ensure_ascii=False), "memory", zero
            )
        self.bump("llm_items", len(missing))
        sub_text, sub_messages = request_text, messages
        if resolved:  # replace the input array with the missing items, keeping ids to merge back
            sub_messages = _with_batch_items(messages, missing)
            sub_text = "\n\n".join(str(m.get("content", "")) for m in sub_messages)
        translate = self.merger.submit if self.merger is not None else self.translate_batch
        final, status, usage = translate(sub_messages, req, sub_text)
        final_items = parse_json_array(final)
        valid = bool(final_items) and all(isinstance(it, dict) and "id" in it and "output" in it for it in final_items)
        if valid and final_items:
            by_id = {str(it["id"]): str(it["output"]) for it in final_items}
            for it in missing:
                out = by_id.get(str(it["id"]))
                if out is not None:
                    self.remember(str(it.get("input", "")), out)
            if resolved and all(str(it["id"]) in by_id for it in missing):
                merged = [{"id": it["id"], "output": resolved.get(str(it["id"]), by_id.get(str(it["id"]), ""))} for it in items]
                final = json.dumps(merged, ensure_ascii=False)
            # the LLM dropped ids: do not merge (there would be empty paragraphs). Return the incomplete answer as is so BabelDOC retries
            # each paragraph; that path also consults memory
        return self._answer(final, status, usage)

    def handle(self, req: dict) -> tuple[int, dict]:
        """Handle one chat/completions request. Returns (HTTP status, JSON payload)."""
        self.bump("requests")
        messages = req.get("messages", [])
        if self.glossary_terms:
            messages = [{**m, "content": with_glossary_terms(str(m.get("content", "")), self.glossary_terms)} for m in messages]
        request_text = "\n\n".join(str(m.get("content", "")) for m in messages)
        kind = request_kind(request_text)
        try:
            if kind == "single":
                code, payload = self._handle_single(messages, req, request_text)
            elif kind == "batch":
                code, payload = self._handle_batch(messages, req, request_text)
            elif (self.replay or self.answered or self.model_works) and is_connectivity_probe(request_text):
                # pdf2zh_next sends "Hello" twice at every start, one after the other, and waits for both. A model that has just answered
                # needs no test, and a rebuild must cost nothing
                code, payload = self._answer("Xin chào", "probe", {"prompt_tokens": 0, "completion_tokens": 0})
            else:
                final, status, usage = self._draft_and_review(messages, req, request_text, None)
                code, payload = self._answer(final, status, usage)
        except LLMError as e:
            self.bump("errors")
            if stops_run(e):  # 402 is no error the OpenAI client in BabelDOC retries
                return 402, {"error": {"message": str(e), "type": str(e.code)}}
            if kind:  # not BabelDOC's probe of the model
                sources = [source_of_single(request_text)] if kind == "single" else sources_of_batch(request_text).values()
                self.fail(sources or [request_text], e)
            if e.code == TRUNCATED:  # the OpenAI client in BabelDOC asks again after a 502, and pays again for the same cut answer
                return 422, {"error": {"message": str(e), "type": TRUNCATED}}
            return 502, {"error": {"message": str(e), "type": "upstream_error"}}
        self.memory.save()
        if self.resume is not None:
            self.resume.save()
        return code, payload

    def close(self):
        if self.dump is not None:
            self.dump.close()
            self.dump = None


def make_handler(state: ProxyState):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"  # keep-alive; with HTTP/1.0 the OpenAI client in BabelDOC hits "server disconnected" and retries

        def log_message(self, fmt, *args):
            pass

        def _json(self, code: int, payload: dict):
            body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def _authorized(self) -> bool:
            if state.token is None or self.headers.get("Authorization", "") == f"Bearer {state.token}":
                return True
            self._json(401, {"error": {"message": "invalid proxy token", "type": "auth_error"}})
            return False

        def do_GET(self):
            if not self._authorized():
                return
            if self.path.rstrip("/").endswith("/models"):
                self._json(200, {"object": "list", "data": [{"id": state.llm.model, "object": "model"}]})
            else:
                self._json(200, {"status": "ok", "stats": state.stats})

        def do_POST(self):
            if not self._authorized():
                return
            if not self.path.rstrip("/").endswith("/chat/completions"):
                self._json(404, {"error": "unsupported path"})
                return
            length = int(self.headers.get("Content-Length", "0"))
            try:
                req = json.loads(self.rfile.read(length).decode("utf-8"))
            except json.JSONDecodeError:
                self._json(400, {"error": "bad json"})
                return
            code, payload = state.handle(req)
            self._json(code, payload)

    return Handler


class Proxy:
    """Proxy running in a background thread of the current process. Use as `with Proxy(state, port) as p: p.base_url`."""

    def __init__(self, state: ProxyState, port: int = 8765, host: str = "127.0.0.1"):
        self.state = state
        try:
            self.server = ThreadingHTTPServer((host, port), make_handler(state))
        except OSError:
            self.server = ThreadingHTTPServer((host, 0), make_handler(state))  # port busy: take any free port
        self.port = self.server.server_address[1]
        self.base_url = f"http://{host}:{self.port}/v1"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.server.shutdown()
        self.server.server_close()
        self.state.close()
