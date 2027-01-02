"""Write the synthetic corpus of every contract: no real document, path or user data.

  corpus/<schema>/*            files in the current format, and in older formats the schema still accepts
  corpus/<schema>/readable/*   older or partly broken files that the readers still open with their own rescue rules (an item
                               dropped or repaired, a line skipped); they do NOT pass the schema
  corpus-invalid/<schema>/*    files the schema rejects (unknown key, negative page, 3-number box, unknown color...)

`.jsonl` files hold one JSON value per line; each line is checked against the schema of one line. Each file is formatted
the way its writer formats it: the core's `json.dumps` (`ensure_ascii=False`, its indent, `0.0` stays `0.0`), Rust's
compact `serde_json::to_string` plus a newline for notes, chat and overrides, and Rust's pretty, key-sorted
`to_string_pretty` without a newline for recents. corpus/README.md says how each reader treats the `readable` and
`corpus-invalid` files.

  uv run python packages/contracts/scripts/make-corpus.py            write the files
  uv run python packages/contracts/scripts/make-corpus.py --check    exit 1 when the committed files differ
"""
from __future__ import annotations

import copy
import hashlib
import json
import sys
from pathlib import Path

PKG = Path(__file__).resolve().parents[1]
CORPUS_DIRS = ("corpus", "corpus-invalid")
KEEP = {"README.md"}

PDF = "/data/papers/sparse-routing.pdf"
OUT = "/data/papers/sparse-routing-vi"
RUN = "20261120T090010-a1b2c3"


def core(value, indent: int | None = None) -> str:
    """A file the core writes with `json.dumps(..., ensure_ascii=False, indent=...)` (no newline at the end)."""
    return json.dumps(value, ensure_ascii=False, indent=indent)


def core_lines(*values) -> str:
    """A `.jsonl` file the core appends to: one `json.dumps` per line. A string is written as is (a broken line)."""
    return "".join((v if isinstance(v, str) else json.dumps(v, ensure_ascii=False)) + "\n" for v in values)


def app(value) -> str:
    """notes, chat, overrides: Rust `serde_json::to_string` (compact) plus a newline."""
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n"


def library(value) -> str:
    """recents.json: Rust `serde_json::to_string_pretty` of `Value`s, so keys sorted, no newline at the end."""
    return json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True)


def without(d: dict, *keys: str) -> dict:
    return {k: v for k, v in d.items() if k not in keys}


def patched(base, change):
    """A deep copy of `base` changed in place by `change(copy)`."""
    value = copy.deepcopy(base)
    change(value)
    return value


# ---------- notes.json ----------

HIGHLIGHT = {
    "id": "h1", "paragraph_id": "p1-02-3f9a1c", "side": "src", "page": 1, "color": "yellow",
    "rects": [[0.12, 0.31, 0.88, 0.335], [0.12, 0.34, 0.5, 0.365]], "text": "sparse routing", "offset": 14,
    "note": "Ý chính của bài: **định tuyến thưa**.", "created_at": "2026-11-20T09:15:00.000Z",
}
NOTES = {"version": 2, "highlights": [
    HIGHLIGHT,
    {"id": "h2", "paragraph_id": "p2-01-77ab02", "side": "dst", "page": 2, "color": "blue", "rects": [[0.1, 0.2, 0.9, 0.25]], "text": "định tuyến",
     "offset": 0, "created_at": "2026-11-20T09:16:00.000Z", "needs_review": True},
    {"id": "h3", "paragraph_id": "", "side": "src", "page": 3, "color": "green", "rects": [], "text": "", "offset": -1, "created_at": "2026-11-20T09:17:00.000Z"},
    {"id": "h4", "paragraph_id": "p3-04-0c0c0c", "side": "dst", "page": 3, "color": "red", "rects": [[0.0, 0.0, 1.0, 1.0]], "text": "dịch sai", "offset": 3,
     "created_at": "2026-11-20T09:18:00.000Z"},
]}


def first_highlight(change):
    return patched(NOTES, lambda n: change(n["highlights"][0]))


# ---------- chat.json ----------

CHAT = {"version": 2, "messages": [
    {"id": "c1", "role": "user", "content": "Đoạn này nói gì?", "paragraph_id": "p1-02-3f9a1c", "quote": "sparse routing", "created_at": "2026-11-20T09:20:00.000Z"},
    {"id": "c2", "role": "assistant", "content": "Đoạn này giới thiệu **định tuyến thưa**.", "created_at": "2026-11-20T09:20:05.000Z"},
    {"id": "c3", "role": "user", "content": "Chương nào bàn về rate limiter?", "created_at": "2026-11-20T09:21:00.000Z"},
    {"id": "c4", "role": "assistant", "content": "Chương 4 [1], và phần chưa dịch ở trang 51 [2].", "scope": "book", "citations": [
        {"n": 1, "page": 12, "paragraph_id": "p12-03-7b2e40", "translated": True},
        {"n": 2, "page": 51, "translated": False, "box": [0.12, 0.3, 0.88, 0.42]},
    ], "created_at": "2026-11-20T09:21:06.000Z"},
]}


def first_message(change):
    return patched(CHAT, lambda c: change(c["messages"][0]))


# ---------- overrides.json ----------

OVERRIDES = {"version": 1, "items": {
    "p1-02-3f9a1c": {"source_key": "3f9a1c0d2b4e6f70", "src_text": "Sparse routing {v1} reduces cost.", "translation": "Định tuyến thưa {v1} giảm chi phí."},
    "p2-01-77ab02": {"source_key": "77ab02e1c3d5f709", "src_text": "Results", "translation": "Kết quả"},
}}


def first_override(change):
    return patched(OVERRIDES, lambda o: change(o["items"]["p1-02-3f9a1c"]))


# ---------- model-catalog (stdout of `twinlex catalog`) ----------
PROVIDER_INFO = {
    "id": "anthropic",
    "label": "Anthropic",
    "prefix": "anthropic",
    "auth": "api_key",
    "billing": "api",
    "fields": [{"name": "ANTHROPIC_API_KEY", "label": "API key", "secret": True}],
    "required_sets": [["ANTHROPIC_API_KEY"]],
    "needs_base_url": False,
    "default_model": "anthropic/claude-haiku-4-5",
    "live": True,
}
PROVIDER_CLOUD = {
    "id": "google-vertex",
    "label": "Google Vertex AI",
    "prefix": "google-vertex",
    "auth": "api_key",
    "billing": "api",
    "fields": [
        {"name": "GOOGLE_CLOUD_API_KEY", "label": "API key", "secret": True},
        {"name": "GOOGLE_CLOUD_PROJECT", "label": "Project ID", "secret": False},
        {"name": "GOOGLE_CLOUD_LOCATION", "label": "Location", "secret": False},
    ],
    "required_sets": [["GOOGLE_CLOUD_API_KEY"], ["GOOGLE_CLOUD_PROJECT", "GOOGLE_CLOUD_LOCATION"]],
    "needs_base_url": False,
    "default_model": None,
    "live": False,
}
ACCOUNT_CLAUDE = {
    "id": "claude",
    "label": "Claude",
    "prefix": "claude",
    "auth": "account",
    "billing": "plan",
    "fields": [],
    "required_sets": [],
    "needs_base_url": False,
    "default_model": None,
    "live": True,
}
PROVIDER_OTHER = {
    "id": "other",
    "label": "Khác (tương thích OpenAI)",
    "prefix": "other",
    "auth": "none",
    "billing": "api",
    "fields": [{"name": "TWINLEX_CUSTOM_API_KEY", "label": "API key", "secret": True}],
    "required_sets": [],
    "needs_base_url": True,
    "default_model": None,
    "live": True,
}
PROVIDERS = [PROVIDER_INFO, PROVIDER_CLOUD, ACCOUNT_CLAUDE, PROVIDER_OTHER]
MODEL_INFO = {"id": "anthropic/claude-haiku-4-5", "name": "Claude Haiku 4.5", "price_in": 1.0, "price_out": 5.0, "max_input_tokens": 200000, "chat": True}
MODEL_UNPRICED = {"id": "other/llama3.2", "name": "llama3.2", "price_in": None, "price_out": None, "max_input_tokens": None, "chat": None}
CATALOG_PROVIDERS = {"providers": PROVIDERS, "provider": None, "models": None, "source": None}
CATALOG_REGISTRY = {"providers": PROVIDERS, "provider": "anthropic", "models": [MODEL_INFO], "source": "registry"}
CATALOG_LIVE = {"providers": PROVIDERS, "provider": "other", "models": [MODEL_UNPRICED], "source": "live"}

# ---------- recents.json ----------

RECENT = {
    "pdf": PDF, "out_dir": OUT, "date": "2026-11-20T09:00:00+07:00", "total_pages": 12, "model": "openai/gpt-5-mini", "pages": None, "status": "ok",
    "opened_at": "2026-11-21T08:00:00+07:00", "last_page": 4, "last_read_at": "2026-11-21T08:30:00+07:00",
    "title": "Sparse Routing for Efficient Document Translation", "title_vi": "Định tuyến thưa cho dịch tài liệu hiệu quả",
    "added_at": "2026-11-20T08:50:00+07:00",
}
UNREAD = {"last_page": None, "last_read_at": None, "title": None, "title_vi": None}
RECENTS = [
    RECENT,
    {"pdf": "/data/papers/scan.pdf", "out_dir": "/data/papers/scan-vi", "date": "2026-11-19T10:00:00+07:00", "total_pages": None, "model": None, "pages": "1-3",
     "status": "new", "opened_at": "2026-11-19T10:00:00+07:00", **UNREAD},
    {**RECENT, "pdf": "/data/papers/failed.pdf", "out_dir": "/data/papers/failed-vi", "status": "error", **UNREAD},
    {**RECENT, "pdf": "/data/papers/old.pdf", "out_dir": "/data/papers/old-vi", "status": "needs_retranslate"},
]
# Before `last_page`, `last_read_at` and the titles; Rust also reads items without the always-written optional keys.
RECENTS_OLDER = [
    {"pdf": PDF, "out_dir": OUT, "date": "2026-11-18T09:00:00+07:00", "total_pages": 12, "model": "openai/gpt-5-mini", "pages": None, "status": "ok",
     "opened_at": "2026-11-18T09:00:00+07:00"},
    {"pdf": "/data/papers/scan.pdf", "out_dir": "/data/papers/scan-vi", "date": "2026-11-18T10:00:00+07:00", "status": "new", "opened_at": "2026-11-18T10:00:00+07:00"},
]

# ---------- result.json ----------

ZERO = {"prompt_tokens": 0, "completion_tokens": 0, "calls": 0, "cost_usd": 0.0, "billing": "api"}
USAGE = {
    "glossary": {"prompt_tokens": 3032, "completion_tokens": 117, "calls": 4, "cost_usd": 0.000899, "billing": "api"},
    "draft": {"prompt_tokens": 6343, "completion_tokens": 735, "calls": 7, "cost_usd": 0.002087, "billing": "api"},
    "review": {"prompt_tokens": 9226, "completion_tokens": 767, "calls": 5, "cost_usd": 0.002906, "billing": "api"},
}
PROXY_STATS = {"requests": 10, "reviewed": 5, "changed": 1, "rejected": 0, "passthrough": 2, "errors": 0, "override": 1, "memory": 0, "resume": 0, "llm_items": 15,
               "reviewed_items": 15, "changed_items": 1}
NO_PROXY = {k: 0 for k in PROXY_STATS}
SEGMENT = {"pages": None, "model": "openai/gpt-5-mini", "finished_at": "2026-11-20T09:02:10+07:00", "translate_s": 98.4, "setup_s": 21.6, "glossary_usd": 0.000899,
           "translate_usd": 0.004993}
SHA = "9f2c1b0e8d7a6c5b4a39281706f5e4d3c2b1a09f8e7d6c5b4a3928170f6e5d4c"
RESULT_OK = {
    "version": "0.1.0", "status": "ok", "input": PDF, "out_dir": OUT, "pages": None, "model": "openai/gpt-5-mini", "review_model": "openai/gpt-5-mini",
    "qps": 8.0, "workers": 16, "source_lang": "en", "run_id": RUN, "run_ids": [RUN], "total_pages": 12, "image_mode": "auto",
    "timing": {"glossary_s": 12.5, "translate_s": 80.2, "toc_s": 0.4, "figures_s": 1.3, "map_s": 4.0},
    "glossary_report": f"{OUT}/sparse-routing.glossary.report.json", "glossary_usage": USAGE["glossary"], "glossary": f"{OUT}/sparse-routing.glossary.csv",
    "proxy_stats": PROXY_STATS, "toc": {"pages": [], "skipped": [], "scanned": False}, "figures": {"found": 0, "drawn": []},
    "outputs": [f"{OUT}/sparse-routing.vi.dual.pdf", f"{OUT}/sparse-routing.vi.mono.pdf"], "paragraph_map_llm_items": 0,
    "paragraph_map": f"{OUT}/paragraphs.json", "paragraph_count": 15, "title": "Sparse Routing for Efficient Document Translation",
    "title_vi": "Định tuyến thưa cho dịch tài liệu hiệu quả", "usage": USAGE, "cost_usd": 0.005892, "billing": "api", "elapsed_s": 120, "segments": [SEGMENT],
    "finished_at": "2026-11-20T09:02:10+07:00",
}
FIRST_RUN = {k: RESULT_OK[k] for k in ("model", "review_model", "glossary_report", "glossary_usage", "usage", "cost_usd", "billing", "elapsed_s", "finished_at", "proxy_stats",
                                          "timing")}
RESULT_REBUILD = {
    **RESULT_OK, "run_id": "20261121T100000-d4e5f6", "run_ids": [RUN, "20261121T100000-d4e5f6"],
    "glossary_terms_changed": ["routing"], "glossary_effective": f"{OUT}/sparse-routing.glossary.effective.csv",
    "override_rejected": [{"id": "p2-01-77ab02", "reason": "thiếu placeholder {v1}"}],
    "usage": {"glossary": ZERO, "draft": {"prompt_tokens": 410, "completion_tokens": 52, "calls": 1, "cost_usd": 0.00012, "billing": "api"}, "review": ZERO}, "cost_usd": 0.00012,
    "elapsed_s": 30, "finished_at": "2026-11-21T10:00:30+07:00", "book_rev": 1, "rebuild": True, "rebuilt_pages": "2-4", "source_sha256": SHA, "first_run": FIRST_RUN,
}
RESULT_APPEND = {
    **RESULT_OK, "pages": "1-8", "run_id": "20261122T110000-0a0b0c", "run_ids": [RUN, "20261122T110000-0a0b0c"],
    "usage": {**USAGE, "review": {**USAGE["review"], "cost_usd": None}}, "cost_usd": None, "models": ["claude/claude-sonnet-4-5", "openai/gpt-5-mini"],
    "cost_note": "có lượt không biết giá (nhà cung cấp không báo giá và danh mục không có giá của model)",
    "segments": [{**SEGMENT, "pages": "1-4"}, {**SEGMENT, "pages": "5-8", "finished_at": "2026-11-22T11:03:00+07:00", "glossary_usd": None, "translate_usd": None}],
    "finished_at": "2026-11-22T11:03:00+07:00", "appended": "5-8", "source_sha256": SHA, "book_rev": 1, "first_run": FIRST_RUN,
}
# `_rebuild_nothing`: the old result with the no-op run spread over it.
RESULT_REBUILD_NOTHING = {
    **RESULT_OK, "rebuild": True, "rebuilt_pages": "", "elapsed_s": 0, "finished_at": "2026-11-21T12:00:00+07:00", "cost_usd": 0.0, "proxy_stats": NO_PROXY,
    "run_id": "20261121T120000-111111", "run_ids": [RUN, "20261121T120000-111111"], "usage": {"glossary": ZERO, "draft": ZERO, "review": ZERO},
    "paragraph_map_llm_items": 0, "first_run": FIRST_RUN,
}
SLIDES = "/data/papers/slides-vi"
RESULT_IMAGE_PAGES = {
    **RESULT_OK, "input": "/data/papers/slides.pdf", "out_dir": SLIDES, "total_pages": 3,
    "timing": {"vision_s": 3.1, "glossary_s": 5.0, "translate_s": 22.4, "render_s": 1.9, "map_s": 0.8},
    "glossary_report": f"{SLIDES}/slides.glossary.report.json", "glossary": f"{SLIDES}/slides.glossary.csv",
    "image_pages": [2, 3], "unread_pages": [1], "vision_layer": f"{SLIDES}/slides.vision.pdf", "proxy_stats": {**PROXY_STATS, "placeholder_retries": 1},
    "layout_warnings": [{"page": 2, "block": 4, "type": "shrunk", "text": "Kiến trúc tổng quan"}], "image_untranslated": [{"page": 3, "text": "Q3"}],
    "image_unchanged": [{"page": 2, "text": "GPU"}], "outputs": [f"{SLIDES}/slides.vi.dual.pdf", f"{SLIDES}/slides.vi.mono.pdf"],
    "paragraph_map": f"{SLIDES}/paragraphs.json", "title": None, "title_vi": None,
}
SCAN = "/data/papers/scan-vi"
RESULT_SCAN = {
    **RESULT_OK, "input": "/data/papers/scan.pdf", "out_dir": SCAN, "timing": {"ocr_s": 40.2, "glossary_s": 10.0, "translate_s": 70.0, "toc_s": 0.2, "map_s": 3.3},
    "ocr": f"{SCAN}/scan.ocr.pdf", "glossary_report": f"{SCAN}/scan.glossary.report.json", "glossary": f"{SCAN}/scan.glossary.csv",
    "toc": {"pages": [2], "skipped": [], "scanned": True},
    "figures": {"found": 2, "drawn": [{"page": 4, "box": [72.0, 100.5, 300.2, 250.0]}], "failed": [{"page": 6, "error": "không đọc được ảnh"}],
                "skipped_outputs": [], "warnings": [], "untranslated": [{"page": 4, "text": "α"}]},
    "outputs": [f"{SCAN}/scan.vi.mono.pdf"], "paragraph_map": f"{SCAN}/paragraphs.json",
}
RESULT_STEP_ERRORS = {
    **without(RESULT_OK, "paragraph_map", "paragraph_count"), "toc": {"error": "không đọc được trang mục lục"}, "figures": {"error": "OCR không chạy được"},
    "paragraph_map_error": "cấu trúc IL của BabelDOC đã đổi (KeyError: 'page')",
}
# A failed run: written before the PDFs, the paragraph map and the title exist.
RESULT_ERROR = {
    "version": "0.1.0", "status": "error", "input": PDF, "out_dir": OUT, "pages": "1-3", "model": "openai/gpt-5-mini", "review_model": None, "qps": 8.0, "workers": 16,
    "source_lang": "ja", "run_id": "20261120T080000-ffffff", "run_ids": ["20261120T080000-ffffff"], "total_pages": 12, "image_mode": "auto",
    "timing": {"glossary_s": 2.0}, "glossary_report": f"{OUT}/sparse-routing.glossary.report.json", "error": "401 Unauthorized (auth, HTTP 401)", "error_code": "auth",
    "usage": {"glossary": {"prompt_tokens": 100, "completion_tokens": 0, "calls": 1, "cost_usd": 0.0, "billing": "api"}, "draft": ZERO, "review": ZERO}, "cost_usd": 0.0,
    "billing": "api",
    "elapsed_s": 3, "finished_at": "2026-11-20T08:00:03+07:00",
}
RESULT_CANCELLED = {**without(RESULT_ERROR, "error", "error_code"), "status": "cancelled", "source_lang": "en", "finished_at": "2026-11-20T08:10:00+07:00"}
# Before `segments` (2026-11-23), `run_id`, `run_ids` and the titles (2026-11-24), `source_lang` (2026-11-27) and `billing` (2026-12-24).
RESULT_OLDER = {
    **without(RESULT_OK, "source_lang", "run_id", "run_ids", "toc", "figures", "paragraph_map_llm_items", "title", "title_vi", "segments", "billing"),
    "usage": {name: without(u, "billing") for name, u in USAGE.items()}, "glossary_usage": without(USAGE["glossary"], "billing"),
    "timing": {"glossary_s": 12.5, "translate_s": 80.2, "map_s": 4.0},
    "proxy_stats": {"requests": 10, "reviewed": 5, "changed": 1, "rejected": 0, "passthrough": 2, "errors": 0}, "finished_at": "2026-11-19T09:02:10+07:00",
}
# Older still: no `status` (before 2026-11-20). Readers classify the directory as "translate again".
RESULT_NO_STATUS = {"version": "0.1.0", "input": PDF, "out_dir": OUT, "pages": None, "model": "openai/gpt-5-mini", "review_model": "openai/gpt-5-mini",
                    "total_pages": 12, "outputs": RESULT_OK["outputs"], "elapsed_s": 118}

# ---------- paragraphs.json ----------


def record(page: int, index: int, kind: str, **extra) -> dict:
    return {
        "id": f"p{page}-{index:02d}-{(page * 7919 + index * 104729) % 0xFFFFFF:06x}", "page": page, "kind": kind,
        "layout_label": ("title" if index == 1 else "text") if kind == "body" else None,
        "src_box": [0.11765, 0.1, 0.88235, 0.15], "dst_boxes": [[0.11765, 0.1, 0.88235, 0.16]],
        "src_text": "Sparse routing reduces the cost of x² translation.", "dst_text": "Định tuyến thưa giảm chi phí dịch x².",
        "source_key": f"{page}{index}".ljust(16, "a"), "src_raw": "Sparse routing reduces the cost of {v1} translation.",
        "dst_raw": "Định tuyến thưa giảm chi phí dịch <style id='1'>{v1}</style>.", **extra,
    }


PARAGRAPHS = {
    "version": 1, "source_pdf": "sparse-routing.pdf", "run_started_at": "2026-11-20T09:00:10+07:00", "generator": "twinlex 0.1.0",
    "paragraphs": [record(1, 1, "body"), record(1, 2, "body", layout_label=None), record(2, 1, "toc", dst_boxes=[[0.1, 0.2, 0.9, 0.25]]), record(3, 1, "image", dst_boxes=[])],
    "book_rev": 2,
}
PARAGRAPHS_OLDER = {**without(PARAGRAPHS, "book_rev"), "paragraphs": [without(r, "layout_label") for r in PARAGRAPHS["paragraphs"]]}


def first_record(change):
    return patched(PARAGRAPHS, lambda p: change(p["paragraphs"][0]))


# ---------- runs.jsonl ----------

RUN_LINE = {
    "run_id": RUN, "kind": "translate", "status": "ok", "source_lang": "en", "started_at": "2026-11-20T09:00:10+07:00", "finished_at": "2026-11-20T09:02:10+07:00",
    "model": "openai/gpt-5-mini", "review_model": "openai/gpt-5-mini", "pages": "1-12", "page_count": 12, "chars": 48213, "usage": USAGE, "cost_usd": 0.005892,
    "billing": "api",
    "timing": {"glossary_s": 12.5, "translate_s": 80.2, "toc_s": 0.4, "figures_s": 1.3, "map_s": 4.0, "ocr_s": None}, "reviewed_items": 15, "changed_items": 1,
}
RUN_APPEND_ERROR = {
    **RUN_LINE, "run_id": "20261122T110000-0a0b0c", "kind": "append", "status": "error", "source_lang": "ja", "model": "claude/claude-sonnet-4-5", "review_model": None, "pages": "5-8",
    "page_count": 4, "chars": 0, "usage": {"glossary": ZERO, "draft": {"prompt_tokens": 900, "completion_tokens": 0, "calls": 2, "cost_usd": None, "billing": "plan"},
                                                 "review": ZERO},
    "cost_usd": None, "billing": "plan", "timing": {"translate_s": 3.2, "ocr_s": None, "glossary_s": None, "map_s": None}, "reviewed_items": 0, "changed_items": 0,
}
RUN_REBUILD_CANCELLED = {**RUN_LINE, "run_id": "20261121T100000-d4e5f6", "kind": "rebuild", "status": "cancelled", "reviewed_items": 0, "changed_items": 0, "download_s": 41.7}

# ---------- review.jsonl ----------

REVIEW = [
    {"ts": 1795640410.25, "status": "items", "items": [{"src_chars": 52, "has_digit": False, "changed": True}, {"src_chars": 7, "has_digit": True, "changed": False}], "run_id": RUN},
    {"ts": 1795640410.5, "status": "changed", "source_key": "11aaaaaaaaaaaaaa", "draft": "Định tuyến thưa làm giảm chi phí.", "final": "Định tuyến thưa giảm chi phí.",
     "src_chars": 52, "run_id": RUN},
    {"ts": 1795640411.0, "status": "rejected", "reason": "mất số 3", "source_key": "12aaaaaaaaaaaaaa", "draft": "Bảng 3", "edited": "Bảng", "run_id": RUN},
    {"ts": 1795640412.0, "status": "changed", "reason": "reference kept verbatim", "source_key": "21aaaaaaaaaaaaaa", "draft": "[1] Vaswani và cộng sự",
     "final": "[1] Vaswani et al.", "run_id": RUN},
]

# ---------- translations.json, glossary-user.applied.json ----------

MEMORY = {"version": 1, "model": "openai/gpt-5-mini", "source_lang": "en", "glossary_sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "items": {
    "11aaaaaaaaaaaaaa": {"src": "Sparse routing reduces the cost of {v1} translation.", "out": "Định tuyến thưa giảm chi phí dịch <style id='1'>{v1}</style>."},
    "12aaaaaaaaaaaaaa": {"src": "Table 3", "out": "Bảng 3"},
}}
APPLIED = {"routing": {"source": "routing", "target": "định tuyến"}, "sparse routing": {"source": "Sparse routing", "target": "định tuyến thưa"}}

# ---------- --progress-json ----------
DOWNLOADING = "Đang tải phần nhận diện bố cục (75 MB, chỉ một lần)"
EVENTS_PREPARE = [  # only in a run that has to download something first
    {"type": "stage", "stage": "prepare", "message": DOWNLOADING, "cost_usd": 0.0},
    {"type": "progress", "stage": "prepare", "percent": 40.0, "current": None, "total": None, "message": DOWNLOADING, "cost_usd": 0.0},
]

EVENTS = [
    {"type": "stage", "stage": "glossary", "message": "Rút và soát bảng thuật ngữ", "cost_usd": 0.0},
    {"type": "progress", "stage": "glossary", "percent": 50.0, "current": 2, "total": 4, "message": "", "cost_usd": 0.00045},
    {"type": "stage", "stage": "translate", "message": "Dịch và dựng lại PDF", "cost_usd": 0.000899},
    {"type": "progress", "stage": "translate", "percent": 100.0, "current": None, "total": None, "message": "Dựng bản đồ đoạn", "cost_usd": None},
    {"type": "done", "result": RESULT_OK},
]
EVENT_ERROR = {"type": "error", "message": "401 Unauthorized (auth, HTTP 401)", "log_path": f"{OUT}/run.log", "cancelled": False, "code": "auth"}
EVENT_CANCELLED = {"type": "error", "message": "đã hủy", "log_path": None, "cancelled": True}

# ---------- assist --stdio (stdin lines written by Rust serde_json, stdout lines by the core) ----------

ASK = {"id": "q1", "type": "ask", "mode": "explain", "model": "openai/gpt-5-mini", "out_dir": OUT, "selection": "sparse routing", "paragraph_id": "p1-02-3f9a1c",
       "side": "src", "messages": []}
ASK_CHAT = {"id": "q2", "type": "ask", "mode": "chat", "out_dir": OUT, "selection": "", "messages": [
    {"role": "user", "content": "Đoạn này nói gì?"}, {"role": "assistant", "content": "Về định tuyến thưa."}, {"role": "user", "content": "Còn hình 2?"}]}
ASK_BOOK = {"id": "q3", "type": "ask", "mode": "chat", "out_dir": OUT, "selection": "", "messages": [
    {"role": "user", "content": "Chương nào bàn về rate limiter?"}], "scope": "book", "pdf": PDF}
THREAD = hashlib.sha256(OUT.encode()).hexdigest()[:16]  # AG-UI threadId: the core hashes out_dir
USAGE = {"prompt_tokens": 812, "completion_tokens": 96, "cost_usd": 0.00031, "billing": "api"}


def run_line(rid: str, event: dict) -> dict:
    """One AG-UI event of the question `rid` in its stdout envelope."""
    return {"id": rid, "event": event}


ASSIST_EVENTS = [
    {"type": "ready", "version": "0.1.0"},
    run_line("q1", {"type": "RUN_STARTED", "threadId": THREAD, "runId": "q1"}),
    run_line("q1", {"type": "TEXT_MESSAGE_START", "messageId": "q1.answer", "role": "assistant"}),
    run_line("q1", {"type": "TEXT_MESSAGE_CONTENT", "messageId": "q1.answer", "delta": "Định tuyến "}),
    run_line("q1", {"type": "TEXT_MESSAGE_CONTENT", "messageId": "q1.answer", "delta": "thưa là…"}),
    run_line("q1", {"type": "TEXT_MESSAGE_END", "messageId": "q1.answer"}),
    run_line("q1", {"type": "RUN_FINISHED", "threadId": THREAD, "runId": "q1", "result": {"usage": USAGE}}),
    run_line("q2", {"type": "RUN_FINISHED", "threadId": THREAD, "runId": "q2", "result": {"usage": {**USAGE, "cost_usd": None}}}),
    run_line("q3", {"type": "RUN_ERROR", "message": "Explain cần selection", "code": "bad_request"}),
    {"type": "error", "message": "Dòng request không phải JSON"},
    run_line("q4", {"type": "RUN_ERROR", "message": "Đã dừng theo yêu cầu", "code": "cancelled"}),
]
# A whole-book question (assist.py): the `search_book` tool call around the index step (progress as an activity snapshot) and the
# rewrite step, its result (excerpt locations, never fed back to the LLM outside the core's fence), then the answer citing [n].
BOOK_RESULT = {
    "passages": [
        {"n": 1, "page": 12, "translated": True, "box": [0.12, 0.3, 0.88, 0.42], "paragraph_id": "p12-03-4539d8", "excerpt": "A rate limiter caps…"},
        {"n": 2, "page": 51, "translated": False, "box": [0.1, 0.55, 0.9, 0.61], "excerpt": "Token buckets refill…"},
    ],
    "skipped_pages": 0,
    "below_threshold": False,
}
INDEXING = {"stage": "index", "done": 120, "total": 480}
INDEXED = {"stage": "done", "done": 480, "total": 480}
ASSIST_BOOK_EVENTS = [
    run_line("q6", {"type": "RUN_STARTED", "threadId": THREAD, "runId": "q6"}),
    run_line("q6", {"type": "TOOL_CALL_START", "toolCallId": "q6.search", "toolCallName": "search_book", "parentMessageId": "q6.answer"}),
    run_line("q6", {"type": "STEP_STARTED", "stepName": "index"}),
    run_line("q6", {"type": "ACTIVITY_SNAPSHOT", "messageId": "q6.index", "activityType": "book_index", "content": INDEXING, "replace": True}),
    run_line("q6", {"type": "ACTIVITY_SNAPSHOT", "messageId": "q6.index", "activityType": "book_index", "content": INDEXED, "replace": True}),
    run_line("q6", {"type": "STEP_FINISHED", "stepName": "index"}),
    run_line("q6", {"type": "STEP_STARTED", "stepName": "rewrite"}),
    run_line("q6", {"type": "STEP_FINISHED", "stepName": "rewrite"}),
    run_line("q6", {"type": "TOOL_CALL_ARGS", "toolCallId": "q6.search", "delta": '{"query": "rate limiter", "keywords": ["token bucket"]}'}),
    run_line("q6", {"type": "TOOL_CALL_END", "toolCallId": "q6.search"}),
    run_line("q6", {
        "type": "TOOL_CALL_RESULT",
        "messageId": "q6.search-result",
        "toolCallId": "q6.search",
        "content": json.dumps(BOOK_RESULT, ensure_ascii=False),
        "role": "tool",
    }),
    run_line("q6", {"type": "TEXT_MESSAGE_START", "messageId": "q6.answer", "role": "assistant"}),
    run_line("q6", {"type": "TEXT_MESSAGE_CONTENT", "messageId": "q6.answer", "delta": "Chương 4 bàn về rate limiter [1], [2]."}),
    run_line("q6", {"type": "TEXT_MESSAGE_END", "messageId": "q6.answer"}),
    run_line("q6", {"type": "RUN_FINISHED", "threadId": THREAD, "runId": "q6", "result": {"usage": USAGE}}),
]
# Written by Rust (`assist.rs` `run_error_line`) when the process stops under a pending question; its unit test compares with this line.
ASSIST_INTERRUPTED = run_line(
    "q5", {"type": "RUN_ERROR", "message": "Trợ lý dừng bất ngờ giữa lúc trả lời. Câu hỏi này chưa được trả lời; hãy hỏi lại.", "code": "interrupted"}
)


def rust_lines(*values) -> str:
    """Lines Rust writes to the assist stdin: compact `serde_json::to_string`, one per line."""
    return "".join(json.dumps(v, ensure_ascii=False, separators=(",", ":")) + "\n" for v in values)


def corpus_files() -> dict[str, str]:
    """Path relative to packages/contracts -> file content."""
    f: dict[str, str] = {}
    # notes.json
    f["corpus/notes/current.json"] = app(NOTES)
    f["corpus/notes/empty.json"] = app({"version": 2, "highlights": []})
    f["corpus/notes/readable/v1.json"] = app({"version": 1, "highlights": [without(h, "color") for h in NOTES["highlights"]]})
    f["corpus/notes/readable/one-broken-item.json"] = app(first_highlight(lambda h: h.update(text=42)))
    f["corpus-invalid/notes/unknown-key.json"] = app(first_highlight(lambda h: h.update(pinned=True)))
    f["corpus-invalid/notes/unknown-top-key.json"] = app({**NOTES, "extra": 1})
    f["corpus-invalid/notes/negative-page.json"] = app(first_highlight(lambda h: h.update(page=-1)))
    f["corpus-invalid/notes/fractional-page.json"] = app(first_highlight(lambda h: h.update(page=1.5)))
    f["corpus-invalid/notes/three-number-box.json"] = app(first_highlight(lambda h: h.update(rects=[[0.1, 0.2, 0.3]])))
    f["corpus-invalid/notes/unknown-color.json"] = app(first_highlight(lambda h: h.update(color="purple")))
    f["corpus-invalid/notes/unknown-side.json"] = app(first_highlight(lambda h: h.update(side="both")))
    f["corpus-invalid/notes/offset-below-minus-one.json"] = app(first_highlight(lambda h: h.update(offset=-2)))
    f["corpus-invalid/notes/missing-created-at.json"] = app(first_highlight(lambda h: h.pop("created_at")))
    f["corpus-invalid/notes/version-string.json"] = app({**NOTES, "version": "2"})
    # chat.json
    f["corpus/chat/current.json"] = app(CHAT)
    f["corpus/chat/empty.json"] = app({"version": 2, "messages": []})
    f["corpus/chat/readable/one-broken-item.json"] = app(first_message(lambda m: m.update(role="system")))
    f["corpus-invalid/chat/unknown-key.json"] = app(first_message(lambda m: m.update(pinned=True)))
    f["corpus-invalid/chat/unknown-role.json"] = app(first_message(lambda m: m.update(role="tool")))
    f["corpus-invalid/chat/missing-content.json"] = app(first_message(lambda m: m.pop("content")))
    f["corpus-invalid/chat/negative-version.json"] = app({**CHAT, "version": -1})
    f["corpus-invalid/chat/citation-with-excerpt.json"] = app(patched(CHAT, lambda c: c["messages"][3]["citations"][0].update(text="excerpt of the book")))
    f["corpus-invalid/chat/citation-without-page.json"] = app(patched(CHAT, lambda c: c["messages"][3]["citations"][1].pop("page")))
    f["corpus-invalid/chat/unknown-scope.json"] = app(patched(CHAT, lambda c: c["messages"][3].update(scope="library")))
    # overrides.json
    f["corpus/overrides/current.json"] = app(OVERRIDES)
    f["corpus/overrides/empty.json"] = app({"version": 1, "items": {}})
    f["corpus/overrides/readable/one-broken-item.json"] = app(first_override(lambda it: it.pop("translation")))
    f["corpus-invalid/overrides/unknown-key.json"] = app(first_override(lambda it: it.update(note="x")))
    f["corpus-invalid/overrides/missing-src-text.json"] = app(first_override(lambda it: it.pop("src_text")))
    f["corpus-invalid/overrides/items-array.json"] = app({"version": 1, "items": []})
    f["corpus-invalid/overrides/version-string.json"] = app({**OVERRIDES, "version": "1"})
    # catalog
    f["corpus/model-catalog/providers.json"] = core(CATALOG_PROVIDERS)
    f["corpus/model-catalog/registry.json"] = core(CATALOG_REGISTRY)
    f["corpus/model-catalog/live.json"] = core(CATALOG_LIVE)
    f["corpus-invalid/model-catalog/unknown-source.json"] = core({**CATALOG_REGISTRY, "source": "cache"})
    f["corpus-invalid/model-catalog/negative-price.json"] = core({**CATALOG_REGISTRY, "models": [{**MODEL_INFO, "price_in": -1}]})
    f["corpus-invalid/model-catalog/missing-fields.json"] = core({**CATALOG_PROVIDERS, "providers": [without(PROVIDER_INFO, "fields")]})
    f["corpus-invalid/model-catalog/unknown-auth.json"] = core({**CATALOG_PROVIDERS, "providers": [{**PROVIDER_INFO, "auth": "cli"}]})
    # recents.json
    f["corpus/recents/current.json"] = library(RECENTS)
    f["corpus/recents/older.json"] = library(RECENTS_OLDER)
    f["corpus/recents/unknown-key.json"] = library([{**RECENT, "pinned": True}])
    f["corpus/recents/empty.json"] = library([])
    f["corpus/recents/readable/one-unknown-status.json"] = library([RECENT, {**RECENT, "pdf": "/data/papers/b.pdf", "status": "archived"}])
    f["corpus-invalid/recents/not-an-array.json"] = library({"items": RECENTS})
    f["corpus-invalid/recents/negative-total-pages.json"] = library([{**RECENT, "total_pages": -1}])
    f["corpus-invalid/recents/missing-pdf.json"] = library([without(RECENT, "pdf")])
    # result.json
    f["corpus/result/ok.json"] = core(RESULT_OK, 2)
    f["corpus/result/rebuild.json"] = core(RESULT_REBUILD, 2)
    f["corpus/result/rebuild-nothing.json"] = core(RESULT_REBUILD_NOTHING, 2)
    f["corpus/result/append.json"] = core(RESULT_APPEND, 2)
    f["corpus/result/image-pages.json"] = core(RESULT_IMAGE_PAGES, 2)
    f["corpus/result/scan-figures.json"] = core(RESULT_SCAN, 2)
    f["corpus/result/step-errors.json"] = core(RESULT_STEP_ERRORS, 2)
    f["corpus/result/error.json"] = core(RESULT_ERROR, 2)
    f["corpus/result/cancelled.json"] = core(RESULT_CANCELLED, 2)
    f["corpus/result/older-no-segments-source-lang-run-ids.json"] = core(RESULT_OLDER, 2)
    f["corpus/result/readable/no-status.json"] = core(RESULT_NO_STATUS, 2)
    f["corpus-invalid/result/unknown-status.json"] = core({**RESULT_OK, "status": "done"}, 2)
    f["corpus-invalid/result/pages-number.json"] = core({**RESULT_OK, "pages": 3}, 2)
    f["corpus-invalid/result/run-ids-string.json"] = core({**RESULT_OK, "run_ids": RUN}, 2)
    f["corpus-invalid/result/three-number-figure-box.json"] = core({**RESULT_SCAN, "figures": {"found": 1, "drawn": [{"page": 4, "box": [1.0, 2.0, 3.0]}]}}, 2)
    # paragraphs.json
    f["corpus/paragraphs/current.json"] = core(PARAGRAPHS, 1)
    f["corpus/paragraphs/older-no-layout-label-book-rev.json"] = core(PARAGRAPHS_OLDER, 1)
    f["corpus/paragraphs/readable/one-broken-record.json"] = core(first_record(lambda r: r.update(src_box=[0.1, 0.2, 0.3])), 1)
    f["corpus-invalid/paragraphs/version-string.json"] = core({**PARAGRAPHS, "version": "1"}, 1)
    f["corpus-invalid/paragraphs/paragraphs-object.json"] = core({**PARAGRAPHS, "paragraphs": {}}, 1)
    f["corpus-invalid/paragraphs/page-zero.json"] = core(first_record(lambda r: r.update(page=0)), 1)
    f["corpus-invalid/paragraphs/unknown-kind.json"] = core(first_record(lambda r: r.update(kind="figure")), 1)
    # runs.jsonl
    f["corpus/runs/current.jsonl"] = core_lines(RUN_LINE, RUN_APPEND_ERROR, RUN_REBUILD_CANCELLED)
    f["corpus/runs/older-no-source-lang.jsonl"] = core_lines({**without(RUN_LINE, "source_lang", "billing"), "usage": RESULT_OLDER["usage"]})
    f["corpus/runs/readable/one-broken-line.jsonl"] = core_lines(RUN_LINE, '{"run_id": "20261120T', {**RUN_LINE, "kind": "export"}, RUN_REBUILD_CANCELLED)
    f["corpus-invalid/runs/negative-page-count.jsonl"] = core_lines({**RUN_LINE, "page_count": -1})
    f["corpus-invalid/runs/missing-usage.jsonl"] = core_lines(without(RUN_LINE, "usage"))
    f["corpus-invalid/runs/unknown-kind.jsonl"] = core_lines({**RUN_LINE, "kind": "export"})
    f["corpus-invalid/runs/null-chars.jsonl"] = core_lines({**RUN_LINE, "chars": None})
    # review.jsonl
    f["corpus/review/current.jsonl"] = core_lines(*REVIEW)
    # before `run_id` (2026-11-24) and, earlier still, `source_key`: Rust skips such lines
    f["corpus/review/readable/older-and-broken.jsonl"] = core_lines(without(REVIEW[1], "run_id"), without(REVIEW[3], "run_id", "source_key"), "not json", REVIEW[2])
    f["corpus-invalid/review/unknown-status.jsonl"] = core_lines({**REVIEW[1], "status": "kept"})
    f["corpus-invalid/review/missing-source-key.jsonl"] = core_lines(without(REVIEW[1], "source_key"))
    # translations.json
    f["corpus/translations/current.json"] = core(MEMORY)
    f["corpus/translations/older-no-source-lang.json"] = core(without(MEMORY, "source_lang", "glossary_sha256"))
    f["corpus/translations/readable/one-broken-item.json"] = core({**MEMORY, "items": {**MEMORY["items"], "broken": {"src": "x", "out": 5}}})
    f["corpus-invalid/translations/version-string.json"] = core({**MEMORY, "version": "1"})
    f["corpus-invalid/translations/items-array.json"] = core({**MEMORY, "items": []})
    # glossary-user.applied.json
    f["corpus/glossary-user-applied/current.json"] = core(APPLIED, 1)
    f["corpus/glossary-user-applied/empty.json"] = core({}, 1)
    f["corpus/glossary-user-applied/readable/one-broken-item.json"] = core({**APPLIED, "broken": {"source": "x"}}, 1)
    f["corpus-invalid/glossary-user-applied/array.json"] = core([APPLIED["routing"]], 1)
    f["corpus-invalid/glossary-user-applied/item-string.json"] = core({"routing": "định tuyến"}, 1)
    # --progress-json
    f["corpus/progress-event/current.jsonl"] = core_lines(*EVENTS_PREPARE, *EVENTS, EVENT_ERROR, EVENT_CANCELLED)
    f["corpus/progress-event/older.jsonl"] = core_lines(without(EVENTS[0], "cost_usd"), without(EVENT_ERROR, "cancelled", "code"), {"type": "done", "result": RESULT_OLDER})
    f["corpus-invalid/progress-event/unknown-type.jsonl"] = core_lines({"type": "log", "message": "x"})
    f["corpus-invalid/progress-event/missing-percent.jsonl"] = core_lines(without(EVENTS[1], "percent"))
    f["corpus-invalid/progress-event/unknown-stage.jsonl"] = core_lines({**EVENTS[0], "stage": "render"})
    f["corpus-invalid/progress-event/done-without-status.jsonl"] = core_lines({"type": "done", "result": RESULT_NO_STATUS})
    # assist stdin
    f["corpus/assist-request/current.jsonl"] = rust_lines(ASK, ASK_CHAT, ASK_BOOK, {"id": "q1", "type": "cancel"})
    f["corpus/assist-request/unknown-key.jsonl"] = rust_lines({**ASK, "id": "q5", "extra": {"nested": True}})
    f["corpus-invalid/assist-request/missing-id.jsonl"] = rust_lines(without(ASK, "id"))
    f["corpus-invalid/assist-request/id-too-long.jsonl"] = rust_lines({**ASK, "id": "q" * 101})
    f["corpus-invalid/assist-request/unknown-type.jsonl"] = rust_lines({"id": "q1", "type": "stop"})
    f["corpus-invalid/assist-request/unknown-mode.jsonl"] = rust_lines({**ASK, "mode": "summarize"})
    f["corpus-invalid/assist-request/unknown-scope.jsonl"] = rust_lines({**ASK_BOOK, "scope": "library"})
    # assist stdout
    f["corpus/assist-event/current.jsonl"] = core_lines(*ASSIST_EVENTS)
    f["corpus/assist-event/rust-interrupted.jsonl"] = core_lines(ASSIST_INTERRUPTED)
    f["corpus/assist-event/book.jsonl"] = core_lines(*ASSIST_BOOK_EVENTS)
    f["corpus-invalid/assist-event/old-delta.jsonl"] = core_lines({"id": "q1", "type": "delta", "text": "x"})
    f["corpus-invalid/assist-event/event-without-id.jsonl"] = core_lines({"event": {"type": "TEXT_MESSAGE_CONTENT", "messageId": "q1.answer", "delta": "x"}})
    f["corpus-invalid/assist-event/event-without-type.jsonl"] = core_lines(run_line("q1", {"messageId": "q1.answer", "delta": "x"}))
    return f


def existing() -> list[str]:
    return sorted(p.relative_to(PKG).as_posix() for d in CORPUS_DIRS if (PKG / d).is_dir() for p in (PKG / d).rglob("*") if p.is_file() and p.name not in KEEP)


def drift() -> list[str]:
    """Files missing, changed, or not written by this script."""
    expected = corpus_files()
    out = [rel for rel in existing() if rel not in expected]
    out += [rel for rel, text in expected.items() if not (PKG / rel).is_file() or (PKG / rel).read_text(encoding="utf-8") != text]
    return sorted(out)


def main(argv: list[str]) -> int:
    if argv not in ([], ["--check"]):
        print(__doc__, file=sys.stderr)
        return 2
    if argv == ["--check"]:
        diff = drift()
        if diff:
            print("corpus differs from scripts/make-corpus.py:\n  " + "\n  ".join(diff), file=sys.stderr)
            return 1
        print("corpus matches scripts/make-corpus.py")
        return 0
    for rel in existing():
        (PKG / rel).unlink()
    files = corpus_files()
    for rel, text in files.items():
        path = PKG / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="")
    print(f"wrote {len(files)} corpus files")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
