"""Test appending to a book translation (`--append`) through a fake LLM server (with a per-run tag and glossary terms).

  uv run pytest -q packages/core/tests/test_append.py

On test books (a 10-page synthetic one, and the 16-page BERT when samples/ is present; translate pages 1–2, then append 3–4, then 5–6), a
document with a contents page inside the new part, and a document mixed with image pages (needs samples/ and Apple Vision):
  - old pages keep their text (the first run's tag is intact), new pages carry the append run's tag; the PDF outline matches the original;
  - the stub log has no request for source text that exists only on old pages;
  - paragraphs.json, translations.json, result.json (pages, segments, book_rev), the glossary (old rows win, new rows are added);
  - pending edits (paragraph edit, glossary term): glossary-user.applied.json is unchanged, the edits still count as pending;
  - rejected: empty --pages, all pages already translated, a different book's PDF, a translation without memory, a plain translation missing
    already-translated pages, mismatched book_rev;
  - failed request, cancel (SIGTERM): every old file is intact, no temporary directory remains; a leftover temporary directory is cleaned
    up.
"""

import hashlib
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest

from support.books import bert_book
from support.paths import CORE, FIXTURES
from twinlex import edits, parmap
from twinlex.memory import TranslationMemory


def make_cli(api_base: str):
    def cli(pdf: Path, out: Path, *extra: str, api_base: str = api_base, wait: bool = True):
        env = {**os.environ, "OPENAI_API_KEY": "stub"}
        cmd = [
            sys.executable,
            "-m",
            "twinlex.cli",
            "translate",
            str(pdf),
            "--out",
            str(out),
            "--no-review",
            "--model",
            "openai/stub",
            "--api-base",
            api_base,
            "--env-file",
            os.devnull,
            *extra,
        ]
        if wait:
            return subprocess.run(cmd, capture_output=True, text=True, env=env, cwd=CORE)
        return subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env, cwd=CORE)

    return cli


def requests(log: Path, since: int = 0) -> list[str]:
    """Content (the messages joined) of each request the stub received, starting from request number `since`."""
    if not log.exists():
        return []
    out = []
    for line in log.read_text(encoding="utf-8").splitlines():
        rec = json.loads(line)
        if rec.get("event") == "request":
            out.append("\n".join(str(m.get("content", "")) for m in rec["body"].get("messages", [])))
    return out[since:]


def result_of(out: Path) -> dict:
    return json.loads((out / "result.json").read_text(encoding="utf-8"))


def page_texts(path: Path) -> list[str]:
    import pymupdf

    with pymupdf.open(str(path)) as doc:
        return [p.get_text() for p in doc]


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def snapshot(out: Path) -> dict[str, str]:
    """Hash every file of the output directory (except run.log, last-run.json, the runs.jsonl ledger and the partial .resume.json, which a
    failed run is allowed to write)."""
    return {
        p.name: sha(p)
        for p in sorted(out.iterdir())
        if p.is_file() and p.name not in ("run.log", "last-run.json", "runs.jsonl", ".resume.json")
    }


def leftovers(out: Path) -> list[str]:
    return [p.name for p in out.parent.iterdir() if ".append-" in p.name or ".rebuild-" in p.name] + [
        p.name for p in out.iterdir() if p.name.startswith((".map-work", ".translations"))
    ]


class Tag:
    """Per-run tag: the stub attaches it to every translation and glossary term it returns."""

    def __init__(self, path: Path):
        self.path = path

    def set(self, value: str) -> None:
        self.path.write_text(value, encoding="utf-8")


@pytest.fixture
def tag(tmp_path) -> Tag:
    tag = Tag(tmp_path / "tag.txt")
    tag.set("ZALPHA")
    return tag


@pytest.mark.slow
def test_book(check, stub_llm, book, tag, tmp_path):
    import pymupdf

    stub, failing = stub_llm(log=True, tag_file=tag.path, terms=book.stub_terms), stub_llm(fail401=True)
    log, cli, tmp = stub.log, make_cli(stub.url), tmp_path
    pdf = book.pdf
    out = tmp / f"{book.stem}-vi"
    first_a, first_b = book.first_terms
    late = book.late_term
    print("== dịch trang 1–2 rồi thêm 3–4")
    tag.set("ZALPHA")
    proc = cli(pdf, out, "--pages", "1-2", "--no-toc")
    check(proc.returncode == 0, f"dịch trang 1–2 xong (mã {proc.returncode}) {proc.stderr[-200:] if proc.returncode else ''}")
    first = result_of(out)
    mono = out / book.out_name("mono")
    check(
        first["pages"] == "1-2" and len(first.get("segments", [])) == 1,
        f"lần đầu: pages 1-2, một phần ({first.get('pages')}, {len(first.get('segments', []))})",
    )
    text1 = page_texts(mono)
    check("ZALPHA" in text1[0] and "ZALPHA" in text1[1] and "ZALPHA" not in text1[2], "trang 1–2 mang mã ZALPHA, trang 3 còn tiếng Anh")
    map1 = parmap.read_map(out)["paragraphs"]
    glossary1 = (out / book.out_name("glossary.csv")).read_text(encoding="utf-8")
    check(
        f"{first_a}-ZALPHA" in glossary1 and f"{first_b}-ZALPHA" in glossary1 and late not in glossary1,
        "bảng thuật ngữ lần đầu có thuật ngữ của trang 1–2",
    )

    # pending edits: one paragraph edit on page 1 and one user glossary term
    target = next(
        r
        for r in map1
        if r["page"] == 1
        and r["kind"] == "body"
        and len(r["src_raw"]) > 150
        and "{v" not in r["src_raw"]
        and r["dst_raw"].startswith("[VI]")
    )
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
    (out / edits.USER_GLOSSARY_FILE).write_text(f"source,target,tgt_lng\n{first_b},bi che,vi\n", encoding="utf-8")
    applied_before = (out / edits.APPLIED_FILE).read_bytes()
    check(bool(edits.changed_terms(edits.load_user_glossary(out), edits.load_applied(out))), "chuẩn bị: có thuật ngữ đang chờ")
    stale = [out.parent / f".{out.name}.append-dead", out.parent / f".{out.name}.rebuild-dead"]
    for d in stale:
        d.mkdir()
        (d / "x").write_text("x")
    old_toc = pymupdf.open(str(pdf)).get_toc()
    before = snapshot(out)
    before_log = (out / "run.log").read_text(encoding="utf-8").count("\n")

    tag.set("ZBETA")
    n0 = len(requests(log))
    t0 = time.monotonic()
    proc = cli(pdf, out, "--append", "--pages", "3-4", "--no-toc")
    took = time.monotonic() - t0
    check(proc.returncode == 0, f"dịch thêm trang 3–4 xong (mã {proc.returncode}) {proc.stderr[-300:] if proc.returncode else ''}")
    res = result_of(out)
    check(
        res["pages"] == "1-4" and res.get("book_rev") == 1 and [s["pages"] for s in res["segments"]] == ["1-2", "3-4"],
        f"result.json: pages, book_rev, hai segments ({res.get('pages')}, {res.get('book_rev')}, "
        f"{[s.get('pages') for s in res.get('segments', [])]})",
    )
    check(
        res["status"] == "ok"
        and res.get("source_sha256") == sha(pdf)
        and res["total_pages"] == book.pages
        and res.get("appended") == "3-4",
        "result.json có source_sha256, total_pages, appended",
    )
    check(
        res["first_run"]["model"] == "openai/stub" and res["first_run"]["cost_usd"] == first["cost_usd"], "first_run giữ thông tin lần đầu"
    )
    check(
        all(k in res["segments"][1] for k in ("model", "finished_at", "translate_s", "setup_s", "glossary_usd", "translate_usd")),
        "mỗi segment có đủ trường ước tính",
    )
    t_mono = page_texts(mono)
    check(len(t_mono) == book.pages and [t for t in t_mono[:2]] == text1[:2], "chữ trang 1–2 giống hệt trước khi thêm (mono)")
    check(
        "ZALPHA" in t_mono[0] and "ZBETA" not in t_mono[0] and "ZBETA" in t_mono[2] and "ZBETA" in t_mono[3] and "ZBETA" not in t_mono[4],
        "trang 3–4 mang mã ZBETA, trang 5 còn tiếng Anh",
    )
    with pymupdf.open(str(mono)) as m:
        check(m.get_toc() == old_toc, "mục lục PDF giống bản gốc")
        check(
            all(m[i].rect == pymupdf.open(str(pdf))[i].rect for i in range(book.pages)) and len(m) == book.pages,
            "số trang và kích thước trang giữ nguyên",
        )
    only12 = {r["src_raw"] for r in map1 if r["page"] <= 2} - {r["src_raw"] for r in parmap.read_map(out)["paragraphs"] if r["page"] > 2}
    sent = "\n".join(
        q for q in requests(log, n0) if "Phần đầu tài liệu:" not in q
    )  # pass 0 reads the start of the document for context, it does not translate it
    leaked = [s for s in only12 if len(s) > 60 and s in sent]
    check(
        len(requests(log, n0)) > 0 and not leaked,
        f"stub không nhận chữ nguồn nào chỉ có ở trang 1–2 ({len(leaked)} bị gửi lại, {len(requests(log, n0))} request)",
    )
    new_map = parmap.read_map(out)
    pages_in_map = sorted({r["page"] for r in new_map["paragraphs"]})
    check(
        pages_in_map[0] == 1 and max(pages_in_map) == 4 and new_map.get("book_rev") == 1,
        f"paragraphs.json có trang 1–{max(pages_in_map)} và book_rev 1",
    )
    old_by_id = {r["id"]: r for r in map1}
    same = all(old_by_id[r["id"]] == r for r in new_map["paragraphs"] if r["id"] in old_by_id and r["page"] <= 2)
    check(same and all(r["id"] in {x["id"] for x in new_map["paragraphs"]} for r in map1), "bản ghi trang 1–2 của bản đồ giữ nguyên")
    mem = TranslationMemory(out / "translations.json")
    check(
        mem.load() and all(r["source_key"] in mem.sources() for r in new_map["paragraphs"]) and mem.model == "openai/stub",
        "translations.json có mọi source_key của bản đồ",
    )
    glossary2 = (out / book.out_name("glossary.csv")).read_text(encoding="utf-8")
    check(
        f"{first_a}-ZALPHA" in glossary2 and f"{first_b}-ZALPHA" in glossary2 and "ZBETA" not in glossary2.replace(f"{late}-ZBETA", ""),
        "bảng thuật ngữ: hàng của lần đầu giữ nguyên bản dịch dù trang 3–4 rút ra bản dịch khác",
    )
    check(f"{late}-ZBETA" in glossary2, "bảng thuật ngữ: hàng mới của trang 3–4 được thêm")
    rep2 = json.loads((out / book.out_name("glossary.report.json")).read_text(encoding="utf-8"))
    check(
        rep2["fingerprint"]["pages"] is None and len(rep2.get("appended", [])) == 1,
        "báo cáo thuật ngữ: dấu vân tay không còn pages, ghi lượt của phần mới",
    )
    check(
        (out / edits.APPLIED_FILE).read_bytes() == applied_before
        and bool(edits.changed_terms(edits.load_user_glossary(out), edits.load_applied(out))),
        "glossary-user.applied.json không đổi, thuật ngữ vẫn đang chờ",
    )
    check(
        (out / edits.OVERRIDES_FILE).is_file() and (out / edits.USER_GLOSSARY_FILE).is_file() and "SUATAY" not in "".join(t_mono[:2]),
        "chỗ sửa còn nguyên và chưa áp lên trang cũ (chờ dựng lại)",
    )
    check(not leftovers(out) and not any(d.exists() for d in stale), f"không còn thư mục tạm, thư mục sót lại bị dọn ({leftovers(out)})")
    check((out / "run.log").read_text(encoding="utf-8").count("\n") > before_log, "run.log nối thêm log của lần dịch thêm")
    check(took < 400, f"dịch thêm 2 trang trong {took:.0f} s")
    changed_files = {k for k, v in snapshot(out).items() if before.get(k) != v}
    check(
        not ({"overrides.json", "glossary-user.csv", "glossary-user.applied.json"} & changed_files),
        f"file của app không bị đụng ({sorted(changed_files)})",
    )

    print("== bị từ chối")
    snap = snapshot(out)

    def refused(extra: list[str], needle: str, what: str, pdf_arg: Path = pdf, out_arg: Path = out):
        proc = cli(pdf_arg, out_arg, *extra)
        ok = proc.returncode != 0 and needle in proc.stderr + proc.stdout
        check(ok, f"{what} ({(proc.stderr.strip().splitlines() or [''])[-1][:140]})")
        return proc

    refused(["--append", "--pages", ""], "cần --pages", "--pages rỗng")
    refused(["--append", "--pages", "1-4"], "đã được dịch rồi", "toàn trang đã dịch")
    refused(["--append", "--pages", "99-120"], "không có trang nào", "trang ngoài tài liệu")
    refused(["--append", "--pages", "5", "--rebuild"], "không đi cùng", "--append với --rebuild")
    refused(["--append", "--pages", "5", "--ignore-cache"], "không đi cùng", "--append với --ignore-cache")
    refused(["--pages", "1-2"], "--append", "dịch thường thiếu trang đã dịch của cuốn nhiều phần")
    other = tmp / "other.pdf"
    with pymupdf.open(str(pdf)) as src:
        src.set_metadata({"title": "khac"})
        src.save(str(other), garbage=0)
    shutil.copyfile(other, tmp / pdf.name)
    refused(["--append", "--pages", "5"], "không phải cuốn sách", "PDF khác đường dẫn", pdf_arg=tmp / pdf.name)
    (tmp / pdf.name).unlink()
    (tmp / "short").mkdir()
    shorter = tmp / "short" / pdf.name  # same file name: checks the page count, not the name
    short_pages = book.pages // 2
    with pymupdf.open(str(pdf)) as src:
        short = pymupdf.open()
        short.insert_pdf(src, from_page=0, to_page=short_pages - 1)
        short.save(str(shorter))
    r = result_of(out)
    (out / "result.json").write_text(json.dumps({**r, "input": str(shorter)}, ensure_ascii=False), encoding="utf-8")
    refused(["--append", "--pages", "5"], f"{short_pages} trang", "khác số trang", pdf_arg=shorter)
    (out / "result.json").write_text(json.dumps({**r, "source_sha256": "0" * 64}, ensure_ascii=False), encoding="utf-8")
    refused(["--append", "--pages", "5"], "sha256", "cùng đường dẫn nhưng khác nội dung")
    (out / "result.json").write_text(json.dumps({**r, "book_rev": 7}, ensure_ascii=False), encoding="utf-8")
    refused(["--append", "--pages", "5"], "không cùng một lần", "book_rev lệch giữa result.json và paragraphs.json")
    (out / "result.json").write_text(json.dumps(r, ensure_ascii=False, indent=2), encoding="utf-8")
    snap_after = snapshot(out)
    check(
        {k: v for k, v in snap_after.items() if k != "result.json"} == {k: v for k, v in snap.items() if k != "result.json"}
        and not leftovers(out),
        "bị từ chối thì không đụng file nào",
    )
    old_book = tmp / "old-book"
    shutil.copytree(out, old_book)
    (old_book / "translations.json").unlink()
    refused(["--append", "--pages", "5"], "bộ nhớ dịch", "bản dịch thiếu bộ nhớ", out_arg=old_book)
    shutil.copyfile(out / "translations.json", old_book / "translations.json")
    (old_book / "paragraphs.json").unlink()
    refused(["--append", "--pages", "5"], "bản đồ đoạn", "bản dịch thiếu bản đồ đoạn", out_arg=old_book)
    refused(["--append", "--pages", "5"], "chưa có bản dịch", "thư mục chưa có bản dịch", out_arg=tmp / "khong-co")

    print("== request lỗi và hủy")
    snap = snapshot(out)
    proc = cli(pdf, out, "--append", "--pages", "5-6", "--no-toc", api_base=failing.url)
    check(
        proc.returncode != 0 and snapshot(out) == snap and not leftovers(out),
        f"stub trả lỗi thì dịch thêm hỏng và mọi file cũ còn nguyên (mã {proc.returncode})",
    )
    check(
        (out / "last-run.json").is_file() and json.loads((out / "last-run.json").read_text(encoding="utf-8"))["status"] == "error",
        "lần hỏng ghi last-run.json",
    )
    tag.set("ZGAMMA")
    p = cli(pdf, out, "--append", "--pages", "5-6", "--no-toc", "--progress-json", wait=False)
    seen = False
    for line in p.stdout:
        ev = json.loads(line)
        if ev["type"] == "progress" and ev["stage"] == "translate" and ev["percent"] > 5:
            seen = True
            p.send_signal(signal.SIGTERM)
            break
    code = p.wait(timeout=60)
    check(seen and code == 130, f"hủy giữa lúc dịch thêm thoát mã 130 (mã {code})")
    check(snapshot(out) == snap and not leftovers(out), "sau khi hủy, mọi file cũ còn nguyên và không còn thư mục tạm")
    check(json.loads((out / "last-run.json").read_text(encoding="utf-8"))["status"] == "cancelled", "last-run.json ghi cancelled")

    print("== thêm phần thứ ba")
    proc = cli(pdf, out, "--append", "--pages", "5-6,9", "--no-toc")
    res = result_of(out)
    check(
        proc.returncode == 0 and res["pages"] == "1-6,9" and len(res["segments"]) == 3 and res["book_rev"] == 2,
        f"phần thứ ba: pages 1-6,9, ba segments, book_rev 2 ({res.get('pages')}, {len(res.get('segments', []))}, {res.get('book_rev')})",
    )
    check(
        page_texts(mono)[:4] == t_mono[:4]
        and "ZGAMMA" in page_texts(mono)[4]
        and "ZGAMMA" in page_texts(mono)[8]
        and "ZGAMMA" not in page_texts(mono)[6],
        "ba phần: trang cũ nguyên, trang 5, 6, 9 mới",
    )
    refused(["--append", "--pages", "5-6"], "đã được dịch rồi", "thêm lại đúng các trang đã dịch")
    proc = cli(pdf, out, "--append", "--pages", f"1-{book.pages}", "--no-toc")
    res = result_of(out)
    check(
        proc.returncode == 0 and res["pages"] is None and len(res["segments"]) == 4,
        f"thêm phần còn lại: cả cuốn thì pages là null ({res.get('pages')})",
    )


@pytest.mark.slow
def test_toc_page_in_new_part(check, stub_llm, book, tag, tmp_path):
    import pymupdf

    stub = stub_llm(log=True, tag_file=tag.path, terms=book.stub_terms)
    cli, tmp = make_cli(stub.url), tmp_path
    print("== trang mục lục nằm trong phần mới")
    doc = pymupdf.open()
    with pymupdf.open(str(book.pdf)) as src, pymupdf.open(str(FIXTURES / "toc.pdf")) as toc_page:  # toc.pdf: build_source("ragged")
        doc.insert_pdf(src, from_page=0, to_page=1)
        doc.insert_pdf(toc_page)
        doc.insert_pdf(src, from_page=2, to_page=3)
    pdf = tmp / "mix-toc.pdf"
    doc.save(str(pdf))
    out = tmp / "mix-toc-vi"
    tag.set("ZALPHA")
    proc = cli(pdf, out, "--pages", "1-2")
    check(proc.returncode == 0, f"dịch trang 1–2 của tài liệu có mục lục (mã {proc.returncode})")
    tag.set("ZBETA")
    proc = cli(pdf, out, "--append", "--pages", "3-5")
    res = result_of(out)
    check(
        proc.returncode == 0 and res.get("toc", {}).get("pages") == [3],
        f"dịch thêm có trang mục lục: dựng lại trang 3 ({res.get('toc')}) {proc.stderr[-200:] if proc.returncode else ''}",
    )
    kinds = {(r["page"], r["kind"]) for r in parmap.read_map(out)["paragraphs"]}
    check(
        {p for p, k in kinds if k == "toc"} == {3} and {p for p, k in kinds if k == "body"} >= {1, 2, 4, 5},
        "bản đồ có hàng mục lục của trang 3 và đoạn thường các trang khác",
    )
    texts = page_texts(out / "mix-toc.vi.mono.pdf")
    check("ZALPHA" in texts[0] and "ZBETA" in texts[3], "trang 1 giữ mã cũ, trang 4 mang mã mới")
    check(not leftovers(out), "không còn thư mục tạm")


@pytest.mark.samples
@pytest.mark.slow
def test_image_page_in_new_part(check, stub_llm, sample, tag, tmp_path):
    """Image pages in the new part; skipped on machines without Apple Vision, like the old script."""
    import pymupdf

    slides = sample("slides/opus-effort-levels.pdf")
    bert = sample("bert/bert.pdf")
    stub = stub_llm(log=True, tag_file=tag.path, terms=bert_book(bert).stub_terms)
    cli, tmp = make_cli(stub.url), tmp_path
    print("== trang ảnh trong phần mới")
    mixed = tmp / "mixed.pdf"
    with pymupdf.open(str(bert)) as bert_doc, pymupdf.open(str(slides)) as sl:
        merged = pymupdf.open()
        merged.insert_pdf(bert_doc, from_page=0, to_page=1)
        merged.insert_pdf(sl, from_page=0, to_page=0)
        merged.save(str(mixed))
    mout = tmp / "mixed-vi"
    tag.set("ZALPHA")
    cli(mixed, mout, "--pages", "1-2")
    tag.set("ZBETA")
    proc = cli(mixed, mout, "--append", "--pages", "3")
    if proc.returncode != 0 and "Vision" in proc.stderr:
        pytest.skip("máy không có Apple Vision: bỏ qua trang ảnh")
    res = result_of(mout)
    check(
        proc.returncode == 0 and res.get("image_pages") == [3] and res["pages"] is None,
        f"dịch thêm trang ảnh (mã {proc.returncode}, pages {res.get('pages')}) {proc.stderr[-200:] if proc.returncode else ''}",
    )
    kinds = {(r["page"], r["kind"]) for r in parmap.read_map(mout)["paragraphs"]}
    check(
        {p for p, k in kinds if k == "body"} == {1, 2} and {p for p, k in kinds if k == "image"} == {3},
        "bản đồ có đoạn thường trang 1–2 và khối ảnh trang 3",
    )
    check(
        "ZALPHA" in page_texts(mout / "mixed.vi.mono.pdf")[0] and "ZBETA" in page_texts(mout / "mixed.vi.mono.pdf")[2],
        "trang chữ cũ giữ mã, trang ảnh mới mang mã mới",
    )
    check(not leftovers(mout), "không còn thư mục tạm")
