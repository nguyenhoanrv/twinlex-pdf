"""Translate the entry titles of one contents page: one batched request through the existing Vietnamese layer (rules, glossary,
review pass).

The request uses exactly BabelDOC's JSON array format (BATCH_MARKER) so `ProxyState.review_batch` can review it like any other
paragraph.
"""

import json
import re
import unicodedata
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from ..glossary import load_core
from ..llm import LLMError, stops_run
from ..memory import source_key
from ..review import ProxyState, parse_json_array
from ..term_match import occurrence, searchable
from .detect import TocPage

INSTRUCTION = """Dưới đây là tên các mục trên MỘT trang mục lục của sách (layout_label: toc entry). Dịch từng tên mục sang tiếng Việt ngắn gọn, đúng thuật ngữ, theo luật ở trên và glossary.
- Mỗi tên mục là một đơn vị độc lập: không gộp, không tách, không đổi thứ tự.
- Giữ nguyên số, ký hiệu và tên riêng; không thêm số mục hay số trang.
- Bản dịch không dài hơn bản gốc quá nhiều, vì mục lục có chỗ hẹp.
Trả về MỘT mảng JSON cùng độ dài và cùng "id", mỗi phần tử {"id": ..., "output": "tên mục tiếng Việt"}. Không giải thích, không ```json.
"""  # noqa: E501 - LLM prompt text, its line breaks are part of the prompt
MAX_GLOSSARY = 80
PREFIX_RE = re.compile(
    r"^([\d０-９]{1,3}(?:[.．][\d０-９]{1,3})*[.．]?|[A-Z](?:\.\d{1,3})+\.?|第[\d０-９]{1,3}[章節編部])\s+(?=\S)"
)  # "10 ", "2.1 ", "A.1 ", "１.１ ", "第3章 "; "A History" is not a section number


def split_prefix(text: str) -> tuple[str, str]:
    """(section number with trailing space, title part). The title part is the source text the proxy and the translation memory
    key on."""
    m = PREFIX_RE.match(text)
    return (m.group(1) + " ", text[m.end() :]) if m else ("", text)


def glossary_lines(glossary: Path | None, texts: list[str]) -> str:
    if not glossary or not glossary.is_file():
        return ""
    entries = [searchable(t) for t in texts]
    hits = sorted({(s, t) for s, t in load_core(glossary).values() if any(occurrence(s, e) for e in entries)})[:MAX_GLOSSARY]
    return "Glossary (dùng đúng các bản dịch này):\n" + "\n".join(f"- {s} → {t}" for s, t in hits) + "\n\n" if hits else ""


def build_request(system_prompt: str, glossary: Path | None, items: list[tuple[str, str]]) -> str:
    payload = [{"id": i, "input": text, "layout_label": "toc entry"} for i, (_, text) in enumerate(items)]
    return (
        f"{system_prompt.strip()}\n\n{glossary_lines(glossary, [t for _, t in items])}{INSTRUCTION}\n"
        f"## Here is the input:\n\n{json.dumps(payload, ensure_ascii=False, indent=2)}"
    )


def outputs_by_id(raw: str, count: int) -> dict[int, str] | None:
    items = parse_json_array(raw)
    if not items:
        return None
    out: dict[int, str] = {}
    for it in items:
        if isinstance(it, dict) and str(it.get("id", "")).isdigit() and isinstance(it.get("output"), str):
            text = " ".join(unicodedata.normalize("NFC", it["output"]).split())
            if text:
                out[int(it["id"])] = text
    return out if len(out) == count else None


def _prepare(toc: TocPage) -> tuple[list[tuple[str, str]], dict[str, str]]:
    """(the pairs (key, title without section number), key -> section number with trailing space) of the page."""
    keyed = toc.keyed()
    # a section number stuck in the title cell: split it off and reattach it after translation; NFKC because the Noto fonts have
    # no full-width digits (１.１ in Japanese contents pages), so the whole entry could not be redrawn
    prefixes = {key: unicodedata.normalize("NFKC", split_prefix(text)[0]) for key, text in keyed}
    return [(key, split_prefix(text)[1]) for key, text in keyed], prefixes


def _lookup(state: ProxyState, name: str) -> str | None:
    """Existing translation of an entry title (user edits, translation memory, unfinished run), as for any other paragraph; None
    if the LLM must be called."""
    hit = state.lookup(source_key(name), name.strip())
    if not hit:
        return None
    state.bump(hit[1])
    return " ".join(unicodedata.normalize("NFC", hit[0]).split())


def _translate_items(state: ProxyState, glossary: Path | None, system_prompt: str, names: list[str]) -> list[str] | None:
    """One batched request (draft, then review) for `names`; writes the translations to the translation memory. None if the LLM
    fails or returns the wrong format; an error that stops the run is raised."""
    request = build_request(system_prompt, glossary, [("", n) for n in names])
    state.bump("llm_items", len(names))
    try:
        draft = state.complete(state.llm, [{"role": "user", "content": request}])[0]
        final = draft
        if state.review and outputs_by_id(draft, len(names)):
            try:
                final, _ = state.review_batch(request, draft)
            except Exception as e:  # noqa: BLE001 - a review pass error must not lose the draft
                if stops_run(e):
                    raise
                final = draft
    except LLMError as e:
        if stops_run(e):
            raise
        state.fail(names, e)
        return None
    got = outputs_by_id(final, len(names)) or outputs_by_id(draft, len(names))
    if got is None:
        return None
    for j, name in enumerate(names):
        state.remember(name, got[j])
    state.memory.save()
    return [got[j] for j in range(len(names))]


def translate_page(toc: TocPage, state: ProxyState, glossary: Path | None, system_prompt: str) -> bool:
    """Fill `toc.texts` (key -> translation). False if the LLM fails or returns the wrong format: BabelDOC's translation is kept.

    Each entry title goes through `state.lookup` like any other paragraph (user edits, translation memory); only the missing
    titles are sent to the LLM."""
    return translate_pages([toc], state, glossary, system_prompt)[0]


def translate_pages(tocs: list[TocPage], state: ProxyState, glossary: Path | None, system_prompt: str, workers: int = 1) -> list[bool]:
    """`translate_page` for several pages, with the pages' requests running in parallel (at most `workers`). Return each page's
    result in order.

    The result is the same as translating page by page: when a previous page's translation can be looked up again on a later page
    (unfinished run, or translation memory on replay), a title already present on an earlier page is not re-sent in the later
    page's request but waits for that page to finish and is then looked up (so a title repeated across pages such as "Exercises"
    is still translated one way and not paid for twice). If the earlier page fails, those titles are sent in a separate request
    of the later page."""
    shared = state.resume is not None or state.replay  # when sequential, a later page finds the translation the earlier page just wrote
    plans = []
    owner: dict[str, int] = {}  # source_key of a title waiting for the LLM -> first page that sends it
    for p, toc in enumerate(tocs):
        items, prefixes = _prepare(toc)
        outputs: dict[int, str] = {}
        pending: list[int] = []
        waiting: list[int] = []
        for i, (_, name) in enumerate(items):
            key = source_key(name)
            if shared and owner.get(key, p) != p:
                waiting.append(i)
                continue
            text = _lookup(state, name)
            if text is not None:
                outputs[i] = text
            else:
                pending.append(i)
                owner.setdefault(key, p)
        plans.append({"items": items, "prefixes": prefixes, "outputs": outputs, "pending": pending, "waiting": waiting, "ok": bool(items)})

    def run(plan: dict) -> None:
        got = _translate_items(state, glossary, system_prompt, [plan["items"][i][1] for i in plan["pending"]])
        if got is None:
            plan["ok"] = False
            return
        plan["outputs"].update(zip(plan["pending"], got))

    jobs = [plan for plan in plans if plan["ok"] and plan["pending"]]
    if len(jobs) > 1 and workers > 1:
        with ThreadPoolExecutor(max_workers=min(workers, len(jobs))) as pool:
            list(pool.map(run, jobs))
    else:
        for plan in jobs:
            run(plan)

    results = []
    for toc, plan in zip(tocs, plans):
        if plan["ok"] and plan["waiting"]:  # titles from an earlier page: look up its translation, or send them separately if it failed
            missing = []
            for i in plan["waiting"]:
                text = _lookup(state, plan["items"][i][1])
                if text is not None:
                    plan["outputs"][i] = text
                else:
                    missing.append(i)
            if missing:
                got = _translate_items(state, glossary, system_prompt, [plan["items"][i][1] for i in missing])
                if got is None:
                    plan["ok"] = False
                else:
                    plan["outputs"].update(zip(missing, got))
        if plan["ok"]:
            toc.texts = {key: plan["prefixes"][key] + plan["outputs"][i] for i, (key, _) in enumerate(plan["items"])}
        results.append(plan["ok"])
    return results
