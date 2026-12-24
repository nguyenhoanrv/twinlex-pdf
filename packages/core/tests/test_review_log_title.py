"""Offline tests: the review log (review.jsonl), per-paragraph counters, the partial resume state, the paper title, layout labels, cost in
events, the runs ledger.

uv run pytest -q packages/core/tests/test_review_log_title.py

- the five places that write changed/rejected lines to review.jsonl (batch: reference kept verbatim, review accepted, review blocked by
  the guard; single paragraph: blocked by the guard, accepted, including reference entries) all carry run_id and the source paragraph's
  source_key; the single-paragraph route writes reason like the batch route;
- proxy_stats.reviewed_items and changed_items count per paragraph, the old fields keep their meaning;
- ResumeStore: reused for the same fingerprint, dropped when it differs or on "translate again from scratch"; the proxy looks it up after
  edits and memory and writes new translations into it; pass 0 reuses the summary and extracted blocks without calling the LLM;
- paragraphs taken from the partial state rewrite the interrupted run's changed/rejected lines under the new run_id (once per paragraph),
  without calling the LLM;
- a plain translation that finishes keeps only the review.jsonl lines of the new run_ids (pruned only after success);
- a result.json without status (or finished_at) is not a good translation: it is not kept when a re-translation fails, and cannot be
  appended to;
- the title comes from the first consecutive layout_label "title" paragraphs of page 1, then PDF metadata other than the file name, then
  null;
- paragraphs.json carries layout_label from BabelDOC's IL;
- stage and progress events carry cost_usd; Run writes one ledger line, none when it never started.
"""

import io
import json
from pathlib import Path

import pymupdf

from twinlex import parmap
from twinlex.book import BookError, check_not_overwriting, open_book, result_ok
from twinlex.events import Progress
from twinlex.glossary import extract_glossary
from twinlex.memory import TranslationMemory, source_key
from twinlex.pipeline import document_title, previous_ok, prune_review_log
from twinlex.resume import ResumeStore
from twinlex.review import BATCH_MARKER, SINGLE_MARKER, ProxyState
from twinlex.runs import LEDGER_FILE, Run

REFERENCE = (
    "Jacob Devlin, Ming-Wei Chang, and Kenton Lee. 2019. BERT: Pre-training of "
    "deep bidirectional transformers. In Proceedings of NAACL, pages 4171–4186."
)


class ScriptedLLM:
    """Fake LLM: `answers` is the list of replies in call order; counts the calls."""

    def __init__(self, answers: list[str], model: str = "fake/model"):
        self.answers = list(answers)
        self.model = model
        self.calls = 0
        self.failed_calls = 0
        self.usage = {"prompt_tokens": 0, "completion_tokens": 0, "calls": 0, "cost_usd": 0.0}

    def usage_report(self) -> dict:
        return {**self.usage, "calls": self.calls}

    def complete(self, messages, temperature=0.0, **kwargs):
        self.calls += 1
        return self.answers.pop(0), {"prompt_tokens": 1, "completion_tokens": 1}

    def ask(self, prompt: str, temperature: float = 0.0) -> str:
        return self.complete([{"role": "user", "content": prompt}])[0]


def batch_request(inputs: dict[int, str]) -> dict:
    items = [{"id": i, "input": t, "layout_label": "text"} for i, t in inputs.items()]
    return {"messages": [{"role": "user", "content": "Luật...\n\n" + BATCH_MARKER + "\n\n" + json.dumps(items, ensure_ascii=False)}]}


def single_request(text: str) -> dict:
    return {"messages": [{"role": "user", "content": "Luật...\n\n" + SINGLE_MARKER + "\n\n" + text}]}


def log_lines(path: Path) -> list[dict]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []


def test_review_log(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("== review.jsonl: năm chỗ ghi, run_id, source_key, reason")
    log = tmp / "review.jsonl"
    body = "We train the model for 3 epochs with a batch size of 32 on the corpus."
    edited_ok = "Chúng tôi huấn luyện mô hình 3 epoch với lô cỡ 32 trên kho ngữ liệu."
    edited_bad = "Chúng tôi huấn luyện mô hình 4 epoch với lô cỡ 32 trên kho ngữ liệu."
    other = "This paragraph is reviewed and kept exactly as the draft by the reviewer."
    # batch 1: reference entry (the draft translates it) + paragraph corrected by review + paragraph blocked by the guard (number changed)
    # + unchanged paragraph
    draft1 = json.dumps(
        [
            {"id": 1, "output": "Bản dịch của mục tham khảo"},
            {"id": 2, "output": "Nháp 3 epoch lô 32 kho ngữ liệu."},
            {"id": 3, "output": "Nháp 3 epoch lô 32 đoạn ba."},
            {"id": 4, "output": "Đoạn bốn giữ nguyên như bản nháp của người dịch."},
        ],
        ensure_ascii=False,
    )
    review1 = json.dumps(
        [
            {"id": 1, "output": "x"},
            {"id": 2, "output": edited_ok},
            {"id": 3, "output": edited_bad},
            {"id": 4, "output": "Đoạn bốn giữ nguyên như bản nháp của người dịch."},
        ],
        ensure_ascii=False,
    )
    # single paragraph: blocked by the guard, accepted, reference entry (no review pass call)
    draft_llm = ScriptedLLM([draft1, "Nháp 3 epoch lô 32.", "Nháp 3 epoch lô 32 nữa.", "Bản dịch của mục tham khảo"])
    review_llm = ScriptedLLM([review1, edited_bad, edited_ok])
    state = ProxyState(draft_llm, review_llm, review=True, log_path=log, run_id="run-a")
    b3 = body.replace("the corpus", "corpus three")
    code, _ = state.handle(batch_request({1: REFERENCE, 2: body, 3: b3, 4: other}))
    check(code == 200, "lô soát trả lời 200")
    s1 = body + " Single."
    s2 = body + " Second single."
    for text in (s1, s2, REFERENCE):
        state.handle(single_request(text))
    lines = log_lines(log)
    check(bool(lines) and all(line.get("run_id") == "run-a" for line in lines), f"mọi dòng ({len(lines)}) có run_id")
    marked = [line for line in lines if line["status"] in ("changed", "rejected")]
    expect = {
        ("changed", source_key(REFERENCE), "reference kept verbatim"),  # batch: reference
        ("changed", source_key(body), None),  # batch: review accepted
        ("rejected", source_key(b3), "numbers"),  # batch: blocked by the guard
        ("rejected", source_key(s1), "numbers"),  # single paragraph: blocked by the guard
        ("changed", source_key(s2), None),  # single paragraph: accepted
    }
    got = {(m["status"], m.get("source_key"), m.get("reason")) for m in marked}
    check(
        expect <= got,
        f"đủ năm chỗ ghi, mỗi dòng có source_key đúng của đoạn nguồn ({sorted(map(str, got - expect))} thừa, "
        f"{sorted(map(str, expect - got))} thiếu)",
    )
    single_ref = [m for m in marked if m.get("source_key") == source_key(REFERENCE)]
    check(
        len(single_ref) == 2 and all(m.get("reason") == "reference kept verbatim" for m in single_ref),
        "đường một đoạn ghi reason cho mục tham khảo như đường theo lô",
    )
    check(all(m.get("source_key") for m in marked), "mọi dòng changed và rejected có source_key")
    st = state.stats
    check(
        st["reviewed"] == 4 and st["rejected"] == 1 and st["changed"] == 4,
        f"bộ đếm cũ giữ nghĩa: reviewed, rejected theo request; changed theo đoạn ({st})",
    )
    check(
        st["reviewed_items"] == 7 and st["changed_items"] == 4,
        f"reviewed_items và changed_items đếm theo đoạn: 4 + 3 đoạn đã soát, 4 đoạn đổi ({st['reviewed_items']}, {st['changed_items']})",
    )
    check(review_llm.calls == 3, f"mục tham khảo một đoạn không gọi lượt soát ({review_llm.calls} lần gọi soát)")


def test_resume(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("== phần dở dang")
    home = tmp / "book"
    home.mkdir()
    fp = {"pdf_sha256": "abc", "pages": "1-2", "model": "m"}
    store = ResumeStore(home, fp)
    check(store.open() == 0 and not store.path.exists(), "chưa có phần dở dang: không nạp gì")
    store.put(source_key("Alpha text."), "Alpha text.", "VI alpha")
    store.put_chunk("khối một", [("BERT", "BERT")])
    store.put_summary('{"domain": "AI"}')
    store.save(force=True)
    again = ResumeStore(home, dict(fp))
    check(
        again.open() == 1
        and again.get(source_key("Alpha text.")) == "VI alpha"
        and again.chunk("khối một") == [("BERT", "BERT")]
        and again.summary() == '{"domain": "AI"}',
        "cùng dấu vân tay: nạp lại đoạn, khối thuật ngữ và tóm tắt",
    )
    check(ResumeStore(home, dict(fp)).open(fresh=True) == 0 and not again.path.exists(), "dịch lại từ đầu: bỏ phần dở dang")
    store.put(source_key("Beta."), "Beta.", "VI beta")
    store.save(force=True)
    check(
        ResumeStore(home, {**fp, "model": "khác"}).open() == 0 and not store.path.exists(), "khác dấu vân tay (đổi model): bỏ phần dở dang"
    )
    store.path.write_text("{hỏng", encoding="utf-8")
    check(ResumeStore(home, fp).open() == 0 and not store.path.exists(), "file hỏng: bỏ, không lỗi")

    print("== proxy dùng phần dở dang trước khi gọi LLM")
    resume = ResumeStore(home, fp)
    resume.open()
    resume.put(source_key("Done paragraph one."), "Done paragraph one.", "VI một (dở dang)")
    memory = TranslationMemory()
    memory.put(source_key("Memory paragraph."), "Memory paragraph.", "VI bộ nhớ")
    llm = ScriptedLLM([json.dumps([{"id": 2, "output": "VI hai"}])])
    state = ProxyState(
        llm,
        review=False,
        memory=memory,
        replay=True,
        resume=resume,
        overrides={source_key("Override paragraph."): "VI sửa tay"},
        run_id="r",
    )
    code, payload = state.handle(
        batch_request({1: "Done paragraph one.", 2: "New paragraph two.", 3: "Memory paragraph.", 4: "Override paragraph."})
    )
    out = {str(it["id"]): it["output"] for it in json.loads(payload["choices"][0]["message"]["content"])}
    check(
        code == 200 and out == {"1": "VI một (dở dang)", "2": "VI hai", "3": "VI bộ nhớ", "4": "VI sửa tay"},
        f"đoạn dở dang, bộ nhớ, chỗ sửa trả thẳng; chỉ đoạn mới gọi LLM ({out})",
    )
    check(
        state.stats["resume"] == 1 and state.stats["llm_items"] == 1 and llm.calls == 1,
        f"proxy_stats.resume đếm đoạn lấy từ phần dở dang ({state.stats})",
    )
    check(
        resume.get(source_key("New paragraph two.")) == "VI hai"
        and json.loads(resume.path.read_text(encoding="utf-8"))["items"].get(source_key("New paragraph two.")),
        "bản dịch mới được ghi vào phần dở dang (cả xuống file)",
    )

    print("== lượt 0 dùng lại tóm tắt và khối đã rút")
    pdf = tmp / "doc.pdf"
    doc = pymupdf.open()
    for n in range(3):
        page = doc.new_page(width=600, height=800)
        page.insert_textbox(
            pymupdf.Rect(50, 50, 550, 750),
            (
                f"Section {n}. The masked language model objective trains a deep "
                f"bidirectional Transformer encoder on large unlabeled corpora. " * 6
            ),
            fontsize=10,
        )
    doc.save(str(pdf))
    gstore = ResumeStore(home, {"g": 1})
    gstore.open()
    first = ScriptedLLM(
        [json.dumps({"domain": "AI", "summary": "Tóm tắt."})]
        + [json.dumps([{"src": "masked language model", "tgt": "mô hình ngôn ngữ che"}])] * 10
    )
    report = extract_glossary(pdf, tmp / "g1.csv", first, workers=1, review=False, log=lambda *_: None, resume=gstore)
    calls_first = first.calls
    gstore.save(force=True)
    again = ResumeStore(home, {"g": 1})
    again.open()
    second = ScriptedLLM([])  # must not be called at all
    report2 = extract_glossary(pdf, tmp / "g2.csv", second, workers=1, review=False, log=lambda *_: None, resume=again)
    check(
        calls_first == 1 + report["chunks"] and second.calls == 0,
        f"lần chạy lại cùng dấu vân tay không gọi LLM cho tóm tắt và {report['chunks']} khối ({calls_first} rồi {second.calls} lần gọi)",
    )
    check(
        report2["domain"] == "AI" and [e["src"] for e in report2["entries"]] == [e["src"] for e in report["entries"]],
        "bảng thuật ngữ dựng từ phần dở dang giống lần đầu",
    )


def test_title(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("== tên bài")
    recs = [
        {
            "id": "p1-01-a",
            "page": 1,
            "kind": "body",
            "layout_label": "text",
            "src_text": "arXiv:1810.04805v2 [cs.CL] 24 May 2019",
            "dst_text": "arXiv",
        },
        {
            "id": "p1-02-b",
            "page": 1,
            "kind": "body",
            "layout_label": "title",
            "src_text": "BERT: Pre-training of Deep Bidirectional Transformers for",
            "dst_text": "BERT: Huấn luyện trước Transformer hai chiều sâu cho",
        },
        {
            "id": "p1-03-c",
            "page": 1,
            "kind": "body",
            "layout_label": "title",
            "src_text": "Language Understanding",
            "dst_text": "hiểu ngôn ngữ",
        },
        {"id": "p1-04-d", "page": 1, "kind": "body", "layout_label": "text", "src_text": "Jacob Devlin", "dst_text": "Jacob Devlin"},
        {"id": "p1-05-e", "page": 1, "kind": "body", "layout_label": "title", "src_text": "Abstract", "dst_text": "Tóm tắt"},
        {"id": "p2-01-f", "page": 2, "kind": "body", "layout_label": "title", "src_text": "1 Introduction", "dst_text": "1 Giới thiệu"},
    ]
    pdf = tmp / "bai-bao.pdf"
    doc = pymupdf.open()
    doc.new_page()
    doc.set_metadata({"title": "Một tên trong metadata"})
    doc.save(str(pdf))
    got = document_title(pdf, list(reversed(recs)))
    check(
        got
        == {
            "title": "BERT: Pre-training of Deep Bidirectional Transformers for Language Understanding",
            "title_vi": "BERT: Huấn luyện trước Transformer hai chiều sâu cho hiểu ngôn ngữ",
        },
        f"ghép các đoạn title liền nhau đầu tiên trên trang 1, theo thứ tự đoạn ({got})",
    )
    check(
        document_title(pdf, [r for r in recs if r["page"] == 2]) == {"title": "Một tên trong metadata", "title_vi": None},
        "trang 1 không có title: dùng metadata, title_vi null",
    )
    same = tmp / "Ten File.pdf"
    doc = pymupdf.open()
    doc.new_page()
    doc.set_metadata({"title": "ten file"})
    doc.save(str(same))
    check(document_title(same, []) == {"title": None, "title_vi": None}, "metadata trùng tên file và không có title: cả hai null")

    print("== layout_label trong paragraphs.json")
    work = tmp / "run"
    work.mkdir()
    paragraphs = [
        {"box": {"x": 50, "y": 700, "x2": 550, "y2": 760}, "text": "Title", "layout_label": "title"},
        {"box": {"x": 50, "y": 400, "x2": 550, "y2": 600}, "text": "Body", "layout_label": "text"},
        {"box": {"x": 50, "y": 100, "x2": 550, "y2": 200}, "text": "Plain", "layout_label": None},
    ]
    page = {"page": 0, "crop": {"x": 0, "y": 0, "x2": 600, "y2": 800}, "paragraphs": paragraphs}
    (work / "source-paragraphs.jsonl").write_text(json.dumps(page), encoding="utf-8")
    tracked = [{"input": t, "output": f"VI {t}", "pdf_unicode": t} for t in ("Title", "Body", "Plain")]
    (work / "translate_tracking.json").write_text(json.dumps({"page": [{"paragraph": tracked}]}), encoding="utf-8")
    records = parmap.read_paragraphs(work, same)
    check(
        [r["layout_label"] for r in records] == ["title", "text", None],
        f"mỗi đoạn có layout_label của BabelDOC, null khi không có ({[r['layout_label'] for r in records]})",
    )
    rows = parmap.records_from_rows(
        "toc", [{"page": 0, "box": [10, 10, 100, 20], "page_w": 600, "page_h": 800, "src": "a", "dst": "b", "source_key": "k"}]
    )
    check(rows[0]["layout_label"] is None, "đoạn mục lục và trang ảnh (không từ BabelDOC) có layout_label null")


def test_events_and_ledger(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("== cost_usd trong sự kiện")
    buf = io.StringIO()
    p = Progress(jsonl=True, out=buf)
    p.stage("glossary", "x")
    spent = [0.0]
    p.set_cost_source(lambda: spent[0])
    spent[0] = 0.0123
    p.progress("glossary", 50.0, 1, 2)
    p.set_cost_source(lambda: None)
    p.callback("translate")(1, 4)
    events = [json.loads(line) for line in buf.getvalue().splitlines()]
    check(
        [e.get("cost_usd", "thiếu") for e in events] == [0.0, 0.0123, None],
        f"stage và progress mang cost_usd: 0 khi chưa tốn, số khi biết giá, null khi không biết ({[e.get('cost_usd') for e in events]})",
    )
    p.done({"cost_usd": 1})
    check("cost_usd" not in json.loads(buf.getvalue().splitlines()[-1]), "sự kiện done giữ nguyên dạng (tiền nằm trong result)")

    print("== sổ lần chạy")
    home = tmp / "ledger"
    home.mkdir()
    run = Run(kind="translate", home=home, model="m", review_model=None)
    check(run.write("error") is None and not (home / LEDGER_FILE).exists(), "lần chạy chưa bắt đầu (bị từ chối ở bước kiểm) không ghi sổ")
    run.started = True

    class Used:
        def __init__(self, cost):
            self.cost = cost

        def usage_report(self):
            return {"prompt_tokens": 10, "completion_tokens": 2, "calls": 1, "cost_usd": self.cost}

    run.llms = {"glossary": Used(0.01), "draft": Used(0.02)}
    run.result = {"timing": {"glossary_s": 1.5, "translate_s": 3.0, "toc_s": 0.1}, "proxy_stats": {"reviewed_items": 5, "changed_items": 2}}
    rec = run.write("cancelled")
    run2 = Run(kind="append", home=home, started=True)
    run2.llms = {"draft": Used(None)}
    rec2 = run2.write("ok")
    lines = [json.loads(line) for line in (home / LEDGER_FILE).read_text(encoding="utf-8").splitlines()]
    check(len(lines) == 2 and lines[0] == rec and lines[1] == rec2, "mỗi lần ghi nối đúng một dòng")
    keys = {
        "run_id",
        "kind",
        "status",
        "source_lang",
        "started_at",
        "finished_at",
        "model",
        "review_model",
        "pages",
        "page_count",
        "chars",
        "usage",
        "cost_usd",
        "timing",
        "reviewed_items",
        "changed_items",
    }
    check(set(rec) == keys, f"dòng có đủ trường ({sorted(set(rec) ^ keys)})")
    check(
        rec["status"] == "cancelled"
        and rec["cost_usd"] == 0.03
        and rec["usage"]["review"]["calls"] == 0
        and rec["usage"]["draft"]["cost_usd"] == 0.02,
        "tiền của lần bị hủy, lượt không chạy có usage 0",
    )
    check(
        rec["timing"] == {"glossary_s": 1.5, "translate_s": 3.0, "toc_s": 0.1, "ocr_s": None, "map_s": None}
        and rec["reviewed_items"] == 5
        and rec["changed_items"] == 2,
        f"timing có đủ bốn bước (null khi không chạy), bộ đếm theo đoạn ({rec['timing']})",
    )
    check(
        rec2["cost_usd"] is None and rec2["kind"] == "append" and rec2["run_id"] != rec["run_id"],
        "lượt không biết giá: cost_usd null; run_id khác nhau",
    )


def test_resume_reviews(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("== phần dở dang giữ dòng soát, lần chạy lại ghi lại dưới run_id mới")
    home = tmp / "resume-review"
    home.mkdir()
    log = home / "review.jsonl"
    fp = {"pdf_sha256": "def", "pages": None, "model": "m"}
    body = "We train the model for 3 epochs with a batch size of 32 on the corpus."
    bad = body.replace("the corpus", "corpus two")
    kept = "This paragraph is reviewed and kept exactly as the draft by the reviewer."
    edited_ok = "Chúng tôi huấn luyện mô hình 3 epoch với lô cỡ 32 trên kho ngữ liệu."
    draft = json.dumps(
        [
            {"id": 1, "output": "Nháp 3 epoch lô 32 kho ngữ liệu."},
            {"id": 2, "output": "Nháp 3 epoch lô 32 đoạn hai."},
            {"id": 3, "output": "Đoạn ba giữ nguyên như bản nháp."},
        ],
        ensure_ascii=False,
    )
    reviewed = json.dumps(
        [
            {"id": 1, "output": edited_ok},
            {"id": 2, "output": "Nháp 4 epoch lô 32 đoạn hai."},
            {"id": 3, "output": "Đoạn ba giữ nguyên như bản nháp."},
        ],
        ensure_ascii=False,
    )
    first = ResumeStore(home, fp)
    first.open()
    state = ProxyState(ScriptedLLM([draft]), ScriptedLLM([reviewed]), review=True, log_path=log, resume=first, run_id="run-1")
    code, _ = state.handle(batch_request({1: body, 2: bad, 3: kept}))
    first.save(force=True)  # interrupted run: the partial state is written one last time
    old = [line for line in log_lines(log) if line["status"] in ("changed", "rejected")]
    check(
        code == 200 and {(m["status"], m["source_key"]) for m in old} == {("changed", source_key(body)), ("rejected", source_key(bad))},
        f"lần đầu ghi một dòng changed và một dòng rejected ({len(old)})",
    )
    saved = json.loads(first.path.read_text(encoding="utf-8"))["items"]
    check(
        len(saved[source_key(body)].get("reviews", [])) == 1
        and "run_id" not in saved[source_key(body)]["reviews"][0]
        and "reviews" not in saved[source_key(kept)],
        "phần dở dang lưu dòng soát (chưa có run_id) cùng đoạn; đoạn không đổi không có dòng soát",
    )

    again = ResumeStore(home, dict(fp))
    check(again.open() == 3 and len(again.reviews(source_key(bad))) == 1, "nạp lại phần dở dang có cả dòng soát")
    state2 = ProxyState(
        ScriptedLLM([]), ScriptedLLM([]), review=True, log_path=log, resume=again, run_id="run-2"
    )  # calling the LLM is an error (empty answer list)
    for _ in range(2):  # BabelDOC may ask for the same paragraph again: the review line is rewritten only once
        code, _ = state2.handle(batch_request({1: body, 2: bad, 3: kept}))
    state2.handle(single_request(body))
    new = [line for line in log_lines(log) if line.get("run_id") == "run-2"]

    def strip(m: dict) -> dict:
        return {k: v for k, v in m.items() if k != "run_id"}

    check(
        code == 200 and state2.stats["resume"] == 7 and state2.stats["llm_items"] == 0,
        f"chạy lại lấy cả ba đoạn từ phần dở dang, không gọi LLM ({state2.stats})",
    )
    check(
        sorted(map(json.dumps, map(strip, new))) == sorted(map(json.dumps, map(strip, old))),
        f"dòng soát của lần bị ngắt được ghi lại đúng một lần dưới run_id mới ({len(new)} dòng)",
    )

    again.put(source_key(body), body.strip(), edited_ok)
    check(len(again.reviews(source_key(body))) == 1, "ghi lại cùng bản dịch không kèm dòng soát (đường bổ sung bộ nhớ) giữ dòng soát đã có")
    again.put(source_key(body), body.strip(), "Bản dịch khác")
    check(again.reviews(source_key(body)) == [], "bản dịch đổi thì dòng soát cũ bị bỏ")
    again.path.write_text(
        json.dumps(
            {
                "version": 1,
                "fingerprint": fp,
                "items": {
                    "k": {"src": "a", "out": "b", "reviews": "hỏng"},
                    "j": {"src": "c", "out": "d", "reviews": [1, {"status": "changed", "run_id": "x"}]},
                },
            }
        ),
        encoding="utf-8",
    )
    loaded = ResumeStore(home, dict(fp))
    check(
        loaded.open() == 2 and loaded.reviews("k") == [] and loaded.reviews("j") == [{"status": "changed"}],
        "dòng soát hỏng trong file bị bỏ, đoạn vẫn dùng được; run_id lỡ có bị bỏ",
    )


def test_review_prune_and_status(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("== dọn nhật ký soát sau dịch thường, result.json thiếu status")
    home = tmp / "prune"
    home.mkdir()
    log = home / "review.jsonl"
    log.write_text(
        "\n".join(
            [
                json.dumps({"run_id": "old", "status": "changed", "source_key": "a"}),
                "{hỏng",
                json.dumps({"run_id": "new", "status": "rejected", "source_key": "b"}),
                json.dumps({"run_id": "new", "status": "items", "items": []}),
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    prune_review_log(home, ["new"])
    check([line["run_id"] for line in log_lines(log)] == ["new", "new"], "chỉ còn dòng của run_ids mới, dòng hỏng bị bỏ")
    prune_review_log(home / "khong-co", ["new"])  # no log yet: no error

    out = home / "doc-vi"
    out.mkdir()
    pdf = out / "doc.vi.mono.pdf"
    pdf.write_bytes(b"%PDF-1.4\n")
    good = {"status": "ok", "finished_at": "2026-11-24T10:00:00+07:00", "outputs": [str(pdf)]}
    legacy = {"outputs": [str(pdf)]}
    path = out / "result.json"
    for value, want, what in (
        (good, True, "status ok và finished_at"),
        (legacy, False, "thiếu status (bản cũ)"),
        ({**good, "finished_at": None}, False, "thiếu finished_at"),
        ({**good, "status": "error"}, False, "status error"),
        ({**good, "outputs": [str(out / "mat.pdf")]}, False, "file kết quả không còn"),
    ):
        path.write_text(json.dumps(value), encoding="utf-8")
        check(previous_ok(path) is want, f"previous_ok: {what} -> {want}")
    check(
        result_ok(good) and not result_ok(legacy) and not result_ok({**good, "finished_at": None}) and not result_ok(None),
        "result_ok cần status ok và finished_at",
    )
    path.write_text("[1, 2]", encoding="utf-8")
    check(previous_ok(path) is False and result_ok([1, 2]) is False, "result.json không phải object: không tốt, không lỗi")

    segments = [{"pages": "1"}, {"pages": "2"}]
    path.write_text(json.dumps({**legacy, "pages": "1-2", "total_pages": 3, "segments": segments}), encoding="utf-8")
    try:
        check_not_overwriting(out, 3, "3")
        check(True, "thư mục bản cũ thiếu status: không chặn dịch thường (app coi là phải dịch lại)")
    except BookError as e:
        check(False, f"thư mục bản cũ thiếu status bị chặn: {e}")
    path.write_text(json.dumps({**good, "pages": "1-2", "total_pages": 3, "segments": segments}), encoding="utf-8")
    try:
        check_not_overwriting(out, 3, "3")
        check(False, "bản dịch tốt nhiều phần phải chặn dịch thường không phủ trang đã dịch")
    except BookError:
        check(True, "bản dịch tốt nhiều phần vẫn chặn dịch thường không phủ trang đã dịch")
    path.write_text(json.dumps(legacy), encoding="utf-8")
    try:
        open_book(home / "doc.pdf", out, "3")
        check(False, "dịch thêm vào thư mục bản cũ thiếu status phải bị từ chối")
    except BookError as e:
        check("chưa có bản dịch tốt" in str(e), f"dịch thêm vào thư mục bản cũ thiếu status bị từ chối ({e})")
