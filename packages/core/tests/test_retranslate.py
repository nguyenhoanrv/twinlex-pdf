"""Test translating already translated pages again (`--append --retranslate reuse|fresh`) through a fake LLM server with a per-run tag.

  uv run pytest -q packages/core/tests/test_retranslate.py

Pages 1-4 of the test book are translated first (tag ZALPHA). Then:
  - `reuse`: page 3 again plus the new page 5 (tag ZBETA): page 3 is laid out again from the translation memory (its paragraphs are not
    sent to the LLM), page 5 is translated; pages not run keep their text; result.json records `retranslated`, `appended` and one more part;
  - `fresh` with a hand edit on page 3 (tag ZGAMMA): page 3's paragraphs go to the LLM again, the hand edit still wins, the glossary is
    untouched (no pass 0 when only retranslating), `segments` does not grow;
  - refused: `--retranslate` without `--append`.
"""

import json

import pytest

from test_append import (
    make_cli,
    page_texts,
    requests,
    result_of,
    sha,
    tag,  # noqa: F401 - pytest fixture shared with the append test
)
from twinlex import edits, parmap
from twinlex.memory import TranslationMemory


@pytest.mark.slow
def test_retranslate(check, stub_llm, book, tag, tmp_path):  # noqa: F811 - `tag` is the imported fixture
    stub = stub_llm(log=True, tag_file=tag.path, terms=book.stub_terms)
    log, cli = stub.log, make_cli(stub.url)
    pdf, out = book.pdf, tmp_path / f"{book.stem}-vi"
    mono = out / book.out_name("mono")

    tag.set("ZALPHA")
    proc = cli(pdf, out, "--pages", "1-4", "--no-toc")
    check(proc.returncode == 0, f"dịch trang 1–4 xong (mã {proc.returncode}) {proc.stderr[-200:] if proc.returncode else ''}")
    before = page_texts(mono)
    map1 = parmap.read_map(out)["paragraphs"]
    only3 = {r["src_raw"] for r in map1 if r["page"] == 3} - {r["src_raw"] for r in map1 if r["page"] != 3}

    print("== dịch lại trang 3 (dùng lại câu đã lưu) và dịch thêm trang 5")
    tag.set("ZBETA")
    n0 = len(requests(log))
    proc = cli(pdf, out, "--append", "--pages", "3,5", "--retranslate", "reuse", "--no-toc")
    check(proc.returncode == 0, f"chạy xong (mã {proc.returncode}) {proc.stderr[-300:] if proc.returncode else ''}")
    res = result_of(out)
    check(
        res.get("retranslated") == "3" and res.get("retranslate_mode") == "reuse" and res.get("appended") == "5",
        f"result.json ghi retranslated 3 và appended 5 ({res.get('retranslated')}, {res.get('appended')})",
    )
    check(
        res["pages"] == "1-5" and [s["pages"] for s in res["segments"]] == ["1-4", "5"],
        f"pages 1-5, thêm đúng một phần cho trang mới ({res.get('pages')}, {[s['pages'] for s in res['segments']]})",
    )
    after = page_texts(mono)
    check([after[i] for i in (0, 1, 3)] == [before[i] for i in (0, 1, 3)], "trang 1, 2, 4 giữ nguyên chữ")
    check(after[2].count("ZALPHA") > after[2].count("ZBETA"), "trang 3 dàn lại từ câu đã lưu (phần lớn vẫn mã ZALPHA)")
    check("ZBETA" in after[4], "trang 5 được dịch mới")
    sent = "\n".join(q for q in requests(log, n0) if "Phần đầu tài liệu:" not in q)
    leaked = [s for s in only3 if len(s) > 60 and s in sent]
    check(len(leaked) <= 1, f"đoạn chỉ có ở trang 3 không gửi lại LLM ({len(leaked)} đoạn bị gửi, ranh giới trang cho phép 1)")
    check({r["page"] for r in parmap.read_map(out)["paragraphs"]} >= {1, 2, 3, 4, 5}, "bản đồ đoạn có trang 1–5")

    print("== dịch lại trang 3 bằng câu mới, có chỗ sửa tay")
    target = next(
        r
        for r in parmap.read_map(out)["paragraphs"]
        if r["page"] == 3
        and r["kind"] == "body"
        and len(r["src_raw"]) > 150
        and "{v" not in r["src_raw"]
        and r["dst_raw"].startswith("[VI]")
    )  # an edit must keep the source's placeholders: pick a paragraph without any, and edit its current translation
    (out / edits.OVERRIDES_FILE).write_text(
        json.dumps(
            {
                "version": 1,
                "items": {
                    target["id"]: {
                        "source_key": target["source_key"],
                        "src_text": target["src_text"],
                        "translation": target["dst_raw"].replace("[VI]", "[SUATAY]", 1),
                    }
                },
            },
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )

    def remembered(key: str) -> str | None:
        memory = TranslationMemory(out / "translations.json")
        memory.load()
        return memory.get(key)

    machine = remembered(target["source_key"])
    glossary = out / book.out_name("glossary.csv")
    glossary_sha, segments_before = sha(glossary), result_of(out)["segments"]
    before = page_texts(mono)
    tag.set("ZGAMMA")
    proc = cli(pdf, out, "--append", "--pages", "3", "--retranslate", "fresh", "--no-toc")
    check(proc.returncode == 0, f"chạy xong (mã {proc.returncode}) {proc.stderr[-300:] if proc.returncode else ''}")
    res = result_of(out)
    check(
        res.get("retranslated") == "3" and res.get("retranslate_mode") == "fresh" and res.get("appended") is None,
        f"result.json ghi retranslated 3, không có appended ({res.get('retranslated')}, {res.get('appended')})",
    )
    check(res["segments"] == segments_before and res["pages"] == "1-5", "segments và pages không đổi")
    after = page_texts(mono)
    check([after[i] for i in (0, 1, 3, 4)] == [before[i] for i in (0, 1, 3, 4)], "trang 1, 2, 4, 5 giữ nguyên chữ")
    check(after[2].count("ZGAMMA") > after[2].count("ZALPHA"), "trang 3 được dịch bằng câu mới (mã ZGAMMA)")
    check("[SUATAY]" in after[2], "chỗ sửa tay trên trang 3 vẫn được áp")
    check(sha(glossary) == glossary_sha, "bảng thuật ngữ không đổi khi chỉ dịch lại")
    check(
        machine is not None and remembered(target["source_key"]) == machine,
        "bộ nhớ dịch vẫn giữ bản máy dịch của đoạn sửa tay (không bị thay bằng chỗ sửa)",
    )

    print("== dịch lại trang 3 dùng lại câu đã lưu, sau khi sửa một thuật ngữ")
    map3 = parmap.read_map(out)["paragraphs"]
    elsewhere = {r["source_key"] for r in map3 if r["page"] != 3}
    term, para = next(
        (w, r)
        for r in map3
        if r["page"] == 3 and r["kind"] == "body" and r["source_key"] not in elsewhere and r["source_key"] != target["source_key"]
        for w in r["src_raw"].split()
        if len(w) > 6 and w.isalpha() and w.lower() not in target["src_raw"].lower()
    )  # a word of a paragraph found only on page 3, absent from the hand-edited paragraph
    (out / edits.USER_GLOSSARY_FILE).write_text(f"source,target\n{term},THUATNGUMOI\n", encoding="utf-8")
    tag.set("ZDELTA")
    n0 = len(requests(log))
    proc = cli(pdf, out, "--append", "--pages", "3", "--retranslate", "reuse", "--no-toc")
    check(proc.returncode == 0, f"chạy xong (mã {proc.returncode}) {proc.stderr[-300:] if proc.returncode else ''}")
    sent = "\n".join(q for q in requests(log, n0) if "Phần đầu tài liệu:" not in q)
    check(para["src_raw"][:60] in sent, f"đoạn có thuật ngữ vừa sửa ({term}) được gửi lại LLM")
    check(target["src_raw"][:60] not in sent, "đoạn sửa tay không bị gửi lại")

    print("== bị từ chối")
    proc = cli(pdf, out, "--pages", "3", "--retranslate", "reuse", "--no-toc")
    check(proc.returncode != 0 and "--retranslate" in proc.stderr, "--retranslate không có --append bị từ chối")
