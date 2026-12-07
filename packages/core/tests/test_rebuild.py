"""Test rebuilding (`--rebuild`), user edits (overrides.json, glossary-user.csv) and the translation memory, through a fake LLM server
(counting requests).

  uv run pytest -q packages/core/tests/test_rebuild.py

On the first 3 pages of the test books (synthetic, and BERT when samples/ is present, see packages/core/tests/support/books.py) and a PDF
with a contents page:
  - edit one paragraph by hand then rebuild: no request reaches the LLM, `proxy_stats.llm_items` is 0, the edited text is in the PDF and in
    the map;
  - edit one contents row then rebuild: the row keeps the edited text, still no LLM call;
  - an edit that loses a placeholder or changes a number is rejected by the guard, with a reason in result.json;
  - glossary edit: `llm_items` equals exactly the number of memory entries whose source text contains the term; rebuilding again with no
    change gives 0; changing it again or deleting the term counts again;
  - a plain "Translate again" with --ignore-cache: paragraph and glossary edits are still there;
  - cancel or fail during a rebuild: the old version is intact, no temporary directory remains;
  - rebuild with no translation or memory yet: a clear error, nothing touched;
  - the cases shared with the app (packages/contracts/fixtures/pending-changes-cases.json): the core's affected-pages rule matches the
    app's `pendingChanges`;
  - per-page rebuild on a two-part book (pages 1–2, then 3–4): only affected pages run again, other pages keep their files unchanged.
Image pages (slides) and the mixed document need samples/ and Apple Vision.
"""

import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest

from support.paths import CORE, FIXTURES, REPO
from twinlex import edits, parmap
from twinlex.book import FIRST_RUN_KEYS
from twinlex.memory import TranslationMemory

UNREACHABLE = "http://127.0.0.1:1/v1"  # nothing listens on port 1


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


def stub_count(log: Path) -> int:
    if not log.exists():
        return 0
    return sum(1 for line in log.read_text(encoding="utf-8").splitlines() if '"event": "request"' in line)


def result_of(out: Path) -> dict:
    return json.loads((out / "result.json").read_text(encoding="utf-8"))


def pdf_text(path: Path) -> str:
    import pymupdf

    with pymupdf.open(str(path)) as doc:
        return "\n".join(p.get_text() for p in doc)


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_overrides(out: Path, items: dict) -> None:
    (out / edits.OVERRIDES_FILE).write_text(json.dumps({"version": 1, "items": items}, ensure_ascii=False), encoding="utf-8")


def write_user_glossary(out: Path, rows: list[tuple[str, str]]) -> None:
    (out / edits.USER_GLOSSARY_FILE).write_text("source,target,tgt_lng\n" + "".join(f"{s},{t},vi\n" for s, t in rows), encoding="utf-8")


def leftovers(out: Path) -> list[str]:
    return [p.name for p in out.parent.iterdir() if ".rebuild-" in p.name] + [
        p.name for p in out.iterdir() if p.name.startswith(".map-work")
    ]


@pytest.mark.slow
def test_edits_and_glossary(check, stub_llm, book, tmp_path):
    stub = stub_llm(log=True)
    log, cli, tmp = stub.log, make_cli(stub.url), tmp_path
    pdf = book.pdf
    out = tmp / f"{book.stem}-vi"
    print("== dịch lần đầu 3 trang")
    n0 = stub_count(log)
    proc = cli(pdf, out, "--pages", "1-3", "--no-toc", "--ignore-cache")
    check(proc.returncode == 0, f"dịch xong (mã {proc.returncode}) {proc.stderr[-200:] if proc.returncode else ''}")
    base = result_of(out)
    check(
        base["proxy_stats"]["llm_items"] > book.min_items_p123
        and base["proxy_stats"]["override"] == 0
        and base["proxy_stats"]["memory"] == 0,
        f"lần đầu: các đoạn đều đi LLM ({base['proxy_stats']})",
    )
    check(stub_count(log) > n0, "máy chủ giả nhận request ở lần dịch đầu")
    data = parmap.read_map(out)
    recs = data["paragraphs"]
    check(all("src_raw" in r and "dst_raw" in r for r in recs), "bản đồ có src_raw và dst_raw cho từng đoạn")
    mem = TranslationMemory(out / "translations.json")
    check(mem.load() and all(r["source_key"] in mem.sources() for r in recs), "translations.json có mọi source_key của bản đồ")
    check(not (out / edits.OVERRIDES_FILE).exists(), "lần đầu không có file sửa của người dùng")
    target = next(
        r
        for r in recs
        if r["page"] == 1
        and r["kind"] == "body"
        and len(r["src_raw"]) > 150
        and "{v" not in r["src_raw"]
        and r["dst_raw"].startswith("[VI]")
    )
    with_ph = next(r for r in recs if "{v" in r["src_raw"] and r["page"] <= 3)
    with_num = next(
        (
            r
            for r in recs
            if any(c.isdigit() for c in r["src_raw"].replace("{v", ""))
            and "{v" not in r["src_raw"]
            and "<style" not in r["src_raw"]
            and len(r["src_raw"]) < 80
            and r["dst_raw"].startswith("[VI]")
        ),
        None,
    )
    mono = out / book.out_name("mono")
    check("SUATAY" not in pdf_text(mono), "trước khi sửa PDF chưa có dấu sửa tay")
    hashes = {p.name: sha(p) for p in out.glob("*.pdf")}

    print("== sửa tay một đoạn rồi dựng lại")
    edited = target["dst_raw"].replace("[VI]", "[SUATAY]", 1)
    write_overrides(out, {target["id"]: {"source_key": target["source_key"], "src_text": target["src_text"], "translation": edited}})
    n = stub_count(log)
    run_log_lines = len((out / "run.log").read_text(encoding="utf-8").splitlines())
    t0 = time.monotonic()
    proc = cli(pdf, out, "--rebuild")
    took = time.monotonic() - t0
    check(proc.returncode == 0, f"dựng lại xong (mã {proc.returncode}) {proc.stderr[-300:] if proc.returncode else ''}")
    res = result_of(out)
    check(
        res["proxy_stats"]["llm_items"] == 0 and res["proxy_stats"]["override"] >= 1 and res["proxy_stats"]["memory"] > 5,
        f"llm_items bằng 0, có ghi đè và bộ nhớ ({res['proxy_stats']})",
    )
    check(stub_count(log) == n, "không có request nào tới LLM trong lúc dựng lại (kể cả lời gọi thử)")
    check(res["cost_usd"] == 0 and res.get("paragraph_map_llm_items") == 0, f"chi phí 0 USD ({res['cost_usd']})")
    real = str(out.resolve())  # macOS: /var is a link to /private/var
    check(
        res.get("rebuild") is True
        and res["out_dir"] == real
        and all(real in o for o in res["outputs"])
        and ".rebuild-" not in json.dumps(res),
        "result.json trỏ về thư mục thật, không còn đường dẫn thư mục tạm",
    )
    check(
        "first_run" in res and res["first_run"]["cost_usd"] == base["cost_usd"] and res["first_run"]["model"] == base["model"],
        "first_run giữ thông tin lần dịch đầu",
    )
    check(res["pages"] == "1-3", "dựng lại dùng lại --pages của lần dịch trước")
    check("SUATAY" in pdf_text(mono), "chữ đã sửa nằm trong PDF dịch")
    new_map = parmap.read_map(out)["paragraphs"]
    check(
        next(r for r in new_map if r["source_key"] == target["source_key"])["dst_text"].startswith("[SUATAY]"), "bản đồ mới có chữ đã sửa"
    )
    check([r["id"] for r in new_map] == [r["id"] for r in recs], "mã đoạn ổn định qua lần dựng lại")
    check(not leftovers(out), f"không còn thư mục tạm ({leftovers(out)})")
    check(
        (out / edits.OVERRIDES_FILE).is_file()
        and json.loads((out / edits.OVERRIDES_FILE).read_text(encoding="utf-8"))["items"][target["id"]]["translation"] == edited,
        "overrides.json còn nguyên",
    )
    check(took < 120, f"dựng lại 3 trang trong {took:.0f} s (dưới 2 phút)")
    check(sha(mono) != hashes[book.out_name("mono")], "PDF mono đã được thay bằng bản mới")
    check(len((out / "run.log").read_text(encoding="utf-8").splitlines()) > run_log_lines, "run.log nối thêm log của lần dựng lại")

    print("== bản sửa bị chốt chặn")
    first_ph = re.search(r"\{v\d+\}", with_ph["dst_raw"]).group(0)
    broken = with_ph["dst_raw"].replace(first_ph, "", 1).replace("[VI]", "[SUATAYB]", 1)
    items = {
        target["id"]: {"source_key": target["source_key"], "src_text": "", "translation": edited},
        with_ph["id"]: {"source_key": with_ph["source_key"], "src_text": "", "translation": broken},
    }
    if with_num:
        items[with_num["id"]] = {"source_key": with_num["source_key"], "src_text": "", "translation": with_num["dst_raw"] + " 99999"}
    items["rac"] = {"source_key": 5, "translation": "x"}
    items["rong"] = {"source_key": "k", "translation": "   "}
    write_overrides(out, items)
    proc = cli(pdf, out, "--rebuild")
    res = result_of(out)
    reasons = {r["id"]: r["reason"] for r in res.get("override_rejected", [])}
    check(
        proc.returncode == 0 and with_ph["id"] in reasons and "placeholder" in reasons[with_ph["id"]],
        f"mất placeholder bị từ chối kèm lý do ({reasons.get(with_ph['id'])})",
    )
    check(not with_num or (with_num["id"] in reasons and "số" in reasons[with_num["id"]]), "thêm số lạ bị từ chối")
    check("rac" in reasons and "rong" in reasons, "mục sai dạng và bản dịch rỗng bị từ chối")
    check(
        target["id"] not in reasons and "SUATAYB" not in pdf_text(mono) and "SUATAY" in pdf_text(mono),
        "bản sửa hợp lệ vẫn được áp, bản bị từ chối thì không",
    )
    check(res["proxy_stats"]["llm_items"] == 0, "bản sửa bị từ chối rơi về bộ nhớ chứ không gọi LLM")
    # changing the decimal separator does not count as changing a number
    check(
        edits.override_problem("Giá 3.5 và 1,000", "Giá 3,5 và 1.000") is None
        and edits.override_problem("a 3 b", "a 4 b") == "số khác chữ nguồn",
        "đổi dấu phân cách số được, đổi chữ số thì không",
    )
    write_overrides(out, {target["id"]: {"source_key": target["source_key"], "src_text": target["src_text"], "translation": edited}})

    print("== sửa thuật ngữ")
    term = book.edit_term
    affected = sum(1 for src in mem.sources().values() if term in src.lower())
    check(affected >= 3, f"bộ nhớ có {affected} mục chứa thuật ngữ thử")
    write_user_glossary(out, [(term, "hai hướng")])
    n = stub_count(log)
    proc = cli(pdf, out, "--rebuild")
    res = result_of(out)
    # a paragraph that already has an override does not go to the LLM even if it contains the term
    overridden_hit = 1 if term in target["src_raw"].lower() else 0
    check(
        proc.returncode == 0 and res["proxy_stats"]["llm_items"] == affected - overridden_hit,
        f"llm_items bằng số mục chứa thuật ngữ ({res['proxy_stats']['llm_items']} so với {affected - overridden_hit})",
    )
    check(
        res.get("glossary_terms_changed") == [term] and (out / book.out_name("glossary.effective.csv")).is_file(),
        "result ghi thuật ngữ đã đổi và bảng hiệu lực được tạo",
    )
    eff = (out / book.out_name("glossary.effective.csv")).read_text(encoding="utf-8")
    check(f"{term},hai hướng,vi" in eff and "source,target,tgt_lng" in eff, "bảng hiệu lực có dòng của người dùng")
    check(
        term not in (out / book.out_name("glossary.csv")).read_text(encoding="utf-8")
        or "hai hướng" not in (out / book.out_name("glossary.csv")).read_text(encoding="utf-8"),
        "bảng do lượt 0 sinh ra không bị ghi đè",
    )
    check(stub_count(log) > n, "đoạn bị ảnh hưởng thật sự đi tới LLM")
    n = stub_count(log)
    proc = cli(pdf, out, "--rebuild")
    res = result_of(out)
    check(
        res["proxy_stats"]["llm_items"] == 0 and stub_count(log) == n and "glossary_terms_changed" not in res,
        "dựng lại lần nữa không đổi gì thì không gọi LLM",
    )
    check(
        list(res["first_run"].items()) == [(k, base[k]) for k in FIRST_RUN_KEYS if k in base],
        "dựng lại không đổi gì: first_run vẫn là các khóa của lần dịch đầu, cùng giá trị và thứ tự",
    )
    write_user_glossary(out, [(term, "hai chiều thật")])
    proc = cli(pdf, out, "--rebuild")
    res = result_of(out)
    check(
        res["proxy_stats"]["llm_items"] == affected - overridden_hit,
        f"đổi bản dịch thuật ngữ tiếp thì tính lại ({res['proxy_stats']['llm_items']})",
    )
    write_user_glossary(out, [])
    proc = cli(pdf, out, "--rebuild")
    res = result_of(out)
    check(
        res["proxy_stats"]["llm_items"] == affected - overridden_hit
        and not (out / book.out_name("glossary.effective.csv")).exists()
        or res["proxy_stats"]["llm_items"] == affected - overridden_hit,
        "xóa thuật ngữ khỏi bảng người dùng cũng làm dịch lại các đoạn chứa nó",
    )
    write_user_glossary(out, [(term, "hai hướng")])
    cli(pdf, out, "--rebuild")

    print("== Dịch lại thường với --ignore-cache và model khác")
    proc = cli(pdf, out, "--pages", "1-3", "--no-toc", "--ignore-cache", "--model", "openai/stub-khac")
    res = result_of(out)
    check(proc.returncode == 0 and res["model"] == "openai/stub-khac", f"dịch lại xong với model khác (mã {proc.returncode})")
    check(
        res["proxy_stats"]["override"] >= 1 and res["proxy_stats"]["memory"] == 0 and res["proxy_stats"]["llm_items"] > book.min_items_p123,
        "dịch lại thường gọi LLM cho phần còn lại nhưng vẫn áp ghi đè",
    )
    check("SUATAY" in pdf_text(mono), "chữ sửa tay còn nguyên sau khi dịch lại")
    eff = (out / book.out_name("glossary.effective.csv")).read_text(encoding="utf-8")
    check(f"{term},hai hướng,vi" in eff, "thuật ngữ sửa còn nguyên trong bảng hiệu lực sau khi lượt 0 chạy lại")
    check(
        json.loads((out / edits.OVERRIDES_FILE).read_text(encoding="utf-8"))["items"][target["id"]]["translation"] == edited,
        "overrides.json không bị ghi đè",
    )

    # a plain pass has no memory to check beforehand: the proxy's guard also rejects the broken edit
    write_overrides(
        out,
        {
            target["id"]: {"source_key": target["source_key"], "src_text": "", "translation": edited},
            with_ph["id"]: {"source_key": with_ph["source_key"], "src_text": "", "translation": broken},
        },
    )
    proc = cli(pdf, out, "--pages", "1-3", "--no-toc", "--ignore-cache")
    res = result_of(out)
    reasons = {r["id"]: r["reason"] for r in res.get("override_rejected", [])}
    check(
        proc.returncode == 0 and with_ph["id"] in reasons and target["id"] not in reasons and "SUATAY" in pdf_text(mono),
        f"dịch lại thường: proxy từ chối bản sửa mất placeholder, theo mã đoạn ({reasons})",
    )
    write_overrides(out, {target["id"]: {"source_key": target["source_key"], "src_text": target["src_text"], "translation": edited}})

    print("== có chỗ sửa thì cache BabelDOC không được che chỗ sửa")
    # setup: one plain translation with the model openai/stub-khac (this run's memory and glossary carry that model); after that, with the
    # same model and without --ignore-cache, the BabelDOC cache would hit unless it is bypassed
    cli(pdf, out, "--pages", "1-3", "--no-toc", "--ignore-cache", "--model", "openai/stub-khac")
    n = stub_count(log)
    mem_items_before = len(json.loads((out / "translations.json").read_text(encoding="utf-8"))["items"])
    glossary_failed_before = json.loads((out / book.out_name("glossary.report.json")).read_text(encoding="utf-8")).get("failed_calls")
    proc = cli(pdf, out, "--pages", "1-3", "--no-toc", "--model", "openai/stub-khac")
    res = result_of(out)
    check(
        proc.returncode == 0 and "SUATAY" in pdf_text(mono) and res["proxy_stats"]["override"] >= 1,
        f"dịch lại cùng model không --ignore-cache: chỗ sửa vẫn được áp ({res['proxy_stats']})",
    )
    check(
        res["proxy_stats"]["llm_items"] == 0 and res["proxy_stats"]["memory"] > book.min_items_p123 and stub_count(log) == n,
        f"bộ nhớ cùng model thay cho cache BabelDOC: không gọi LLM ({res['proxy_stats']}, request mới tới stub: {stub_count(log) - n}, "
        f"model trong bộ nhớ: {json.loads((out / 'translations.json').read_text(encoding='utf-8')).get('model')}, glossary_reused: "
        f"{res.get('glossary_reused')}, bộ nhớ trước: {mem_items_before} mục, failed_calls lượt 0 trước: {glossary_failed_before}, thuật "
        f"ngữ đổi: {res.get('glossary_terms_changed')}, stderr: {proc.stderr[-300:]!r})",
    )
    check(
        json.loads((out / "translations.json").read_text(encoding="utf-8")).get("model") == "openai/stub-khac",
        "translations.json ghi model đã tạo ra bản dịch",
    )
    proc = cli(pdf, out, "--pages", "1-3", "--no-toc", "--model", "openai/stub")
    res = result_of(out)
    check(
        proc.returncode == 0
        and "SUATAY" in pdf_text(mono)
        and res["proxy_stats"]["llm_items"] > book.min_items_p123
        and res["proxy_stats"]["override"] >= 1,
        f"đổi model không --ignore-cache: dịch lại bằng model mới mà vẫn áp chỗ sửa ({res['proxy_stats']})",
    )
    check(json.loads((out / "translations.json").read_text(encoding="utf-8")).get("model") == "openai/stub", "bộ nhớ ghi model mới")

    print("== hủy và hỏng giữa lúc dựng lại")
    before = {p.name: sha(p) for p in out.glob("*.pdf")}
    before_result = (out / "result.json").read_bytes()
    before_map = (out / "paragraphs.json").read_bytes()
    write_user_glossary(out, [(term, "hai hướng"), (book.busy_term, "máy biến áp")])  # forces LLM paragraphs so the rebuild runs longer
    p = cli(pdf, out, "--rebuild", "--progress-json", wait=False)
    seen_translate = False
    for line in p.stdout:
        ev = json.loads(line)
        if ev["type"] == "progress" and ev["stage"] == "translate":
            seen_translate = True
            time.sleep(0.3)
            p.send_signal(signal.SIGTERM)
            break
    code = p.wait(timeout=30)
    check(seen_translate and code == 130, f"hủy giữa lúc dựng lại thoát mã 130 (mã {code})")
    check(
        {q.name: sha(q) for q in out.glob("*.pdf")} == before
        and (out / "result.json").read_bytes() == before_result
        and (out / "paragraphs.json").read_bytes() == before_map,
        "sau khi hủy, PDF, result.json và bản đồ cũ còn nguyên",
    )
    check(json.loads((out / "last-run.json").read_text(encoding="utf-8"))["status"] == "cancelled", "last-run.json ghi status cancelled")
    check(not leftovers(out), f"hủy xong không còn thư mục tạm ({leftovers(out)})")
    # a plain "Translate" again cancelled midway: the good version's translation memory is intact (not gradually overwritten by the
    # partial run)
    mem_before = (out / "translations.json").read_bytes()
    p = cli(pdf, out, "--pages", "1-3", "--no-toc", "--ignore-cache", "--progress-json", wait=False)
    for line in p.stdout:
        ev = json.loads(line)
        if ev["type"] == "progress" and ev["stage"] == "translate" and ev["percent"] > 5:
            p.send_signal(signal.SIGTERM)
            break
    code = p.wait(timeout=60)
    check(
        code == 130 and (out / "translations.json").read_bytes() == mem_before and not (out / ".translations.new.json").exists(),
        f"dịch thường bị hủy: translations.json cũ còn nguyên, không còn file tạm (mã {code})",
    )
    check(
        {q.name: sha(q) for q in out.glob("*.pdf")} == before and (out / "result.json").read_bytes() == before_result,
        "dịch thường bị hủy: PDF và result.json cũ còn nguyên",
    )
    write_user_glossary(out, [(term, "hai hướng"), (book.busy_term, "máy biến áp")])
    proc = cli(pdf, out, "--rebuild", api_base=UNREACHABLE)  # LLM unreachable: busy_term paragraphs need the LLM, so the rebuild fails
    check(
        proc.returncode != 0 and "bị lỗi" in proc.stderr + proc.stdout,
        f"LLM không với tới thì dựng lại báo lỗi, không nuốt lỗi (mã {proc.returncode})",
    )
    check(
        json.loads((out / "last-run.json").read_text(encoding="utf-8"))["status"] == "error",
        "lần hỏng ghi vào last-run.json với status error",
    )
    check(
        {q.name: sha(q) for q in out.glob("*.pdf")} == before
        and (out / "result.json").read_bytes() == before_result
        and (out / "paragraphs.json").read_bytes() == before_map,
        "sau khi hỏng, bản cũ còn nguyên",
    )
    check(not leftovers(out), "hỏng xong không còn thư mục tạm")
    # the old good translation is still usable: the glossary is still not recorded as applied
    check(
        edits.load_applied(out).get(edits.norm(book.busy_term)) is None,
        "thuật ngữ chưa dựng lại thành công thì chưa ghi vào ảnh chụp đã áp",
    )

    print("== dựng lại khi thiếu điều kiện")
    empty = tmp / "chua-dich"
    empty.mkdir()
    proc = cli(pdf, empty, "--rebuild", "--no-toc")
    check(proc.returncode != 0 and "chưa có bản dịch tốt" in proc.stderr, f"chưa dịch lần nào: báo lỗi rõ ({proc.stderr.strip()[-100:]})")
    check(
        sorted(p.name for p in empty.iterdir()) == [] or all(p.name in ("run.log",) for p in empty.iterdir()),
        "không tạo file lạ trong thư mục trống",
    )
    (out / "translations.json").rename(out / "translations.bak")
    before_result = (out / "result.json").read_bytes()
    proc = cli(pdf, out, "--rebuild")
    check(
        proc.returncode != 0 and "bộ nhớ dịch" in proc.stderr and (out / "result.json").read_bytes() == before_result,
        "thiếu translations.json: báo lỗi, không đụng bản cũ",
    )
    (out / "translations.bak").rename(out / "translations.json")
    (out / book.out_name("glossary.csv")).rename(out / book.out_name("glossary.bak"))
    proc = cli(pdf, out, "--rebuild")
    check(proc.returncode != 0 and "bảng thuật ngữ" in proc.stderr, "thiếu bảng thuật ngữ: báo lỗi")
    (out / book.out_name("glossary.bak")).rename(out / book.out_name("glossary.csv"))
    assert not leftovers(out)


@pytest.mark.slow
def test_toc_rows(check, stub_llm, tmp_path):
    """Edit one contents row then rebuild, and edit a glossary term that matches an entry title."""
    stub = stub_llm(log=True)
    log, cli, tmp = stub.log, make_cli(stub.url), tmp_path
    tpdf = tmp / "toc-doc.pdf"
    shutil.copyfile(FIXTURES / "toc.pdf", tpdf)  # support.toc.build_source("ragged")
    tout = tmp / "toc-doc-vi"
    proc = cli(tpdf, tout, "--ignore-cache")
    check(proc.returncode == 0, f"dịch PDF mục lục xong (mã {proc.returncode})")
    rows = [r for r in parmap.read_map(tout)["paragraphs"] if r["kind"] == "toc"]
    row = next(r for r in rows if r["src_text"] == "Introduction")
    write_overrides(tout, {row["id"]: {"source_key": row["source_key"], "src_text": row["src_text"], "translation": "TOCSUA giới thiệu"}})
    n = stub_count(log)
    proc = cli(tpdf, tout, "--rebuild")
    res = result_of(tout)
    check(
        proc.returncode == 0 and res["proxy_stats"]["llm_items"] == 0 and stub_count(log) == n,
        f"sửa hàng mục lục rồi dựng lại: 0 lần gọi LLM ({res['proxy_stats']})",
    )
    check("TOCSUA" in pdf_text(tout / "toc-doc.vi.mono.pdf") and res["toc"]["pages"] == [1], "hàng mục lục giữ chữ đã sửa trong PDF")
    row2 = next(r for r in parmap.read_map(tout)["paragraphs"] if r["source_key"] == row["source_key"])
    check(row2["dst_text"].startswith("TOCSUA"), "bản đồ có hàng đã sửa")
    proc = cli(tpdf, tout, "--ignore-cache")
    check("TOCSUA" in pdf_text(tout / "toc-doc.vi.mono.pdf"), "dịch lại thường: hàng mục lục sửa tay vẫn còn")
    other = next(r for r in rows if r["src_text"] != "Introduction" and r["src_raw"] == r["src_text"])
    write_user_glossary(tout, [(other["src_text"].lower(), "THUATNGU")])
    n = stub_count(log)
    proc = cli(tpdf, tout, "--rebuild")
    res = result_of(tout)
    check(
        proc.returncode == 0 and res["proxy_stats"]["llm_items"] >= 1 and stub_count(log) > n,
        f"sửa thuật ngữ trùng một tên mục: các hàng chứa nó được dịch lại ({res['proxy_stats']['llm_items']})",
    )


@pytest.mark.samples
@pytest.mark.slow
def test_image_pages(check, stub_llm, sample, tmp_path):
    """Image pages (slides) and the mixed document; skipped on machines without Apple Vision, like the old script."""
    import pymupdf

    slides = sample("slides/opus-effort-levels.pdf")
    bert = sample("bert/bert.pdf")
    stub = stub_llm(log=True)
    log, cli, tmp = stub.log, make_cli(stub.url), tmp_path
    out = tmp / "slides-vi"
    proc = cli(slides, out)  # first run has an image-page cache
    res = result_of(out) if (out / "result.json").exists() else {}
    if not res.get("image_pages"):
        pytest.skip("máy không có Apple Vision: bỏ qua trang ảnh")
    check(proc.returncode == 0, f"dịch slide xong (mã {proc.returncode})")
    proc = cli(slides, out)  # second run: the image-page cache hits, the proxy sees no request
    res = result_of(out)
    check(res["proxy_stats"]["llm_items"] == 0, f"lần hai trúng bộ nhớ đệm trang ảnh ({res['proxy_stats']})")
    mem = TranslationMemory(out / "translations.json")
    recs = parmap.read_map(out)["paragraphs"]
    check(
        mem.load() and all(r["source_key"] in mem.sources() for r in recs), "bộ nhớ dịch có đủ khối dù bản dịch đến từ bộ nhớ đệm trang ảnh"
    )
    block = max((r for r in recs if r["kind"] == "image" and "{" not in r["src_raw"]), key=lambda r: len(r["src_raw"]))
    marked = block["dst_raw"].replace("[VI]", "[SLIDESUA]", 1)
    write_overrides(out, {block["id"]: {"source_key": block["source_key"], "src_text": block["src_text"], "translation": marked}})
    n = stub_count(log)
    proc = cli(slides, out, "--rebuild")
    res = result_of(out)
    check(
        proc.returncode == 0 and res["proxy_stats"]["llm_items"] == 0 and stub_count(log) == n,
        f"dựng lại slide: 0 lần gọi LLM ({res['proxy_stats']})",
    )
    check("SLIDESUA" in pdf_text(out / "opus-effort-levels.vi.mono.pdf"), "khối slide đã sửa hiện trong PDF")
    new = {r["id"]: r for r in parmap.read_map(out)["paragraphs"]}
    check(new[block["id"]]["dst_text"].startswith("[SLIDESUA]"), "bản đồ mới có khối slide đã sửa")
    # mixed document: 2 BERT pages + 1 slide
    mixed = tmp / "mixed.pdf"
    with pymupdf.open(str(bert)) as bert_doc, pymupdf.open(str(slides)) as sl:
        merged = pymupdf.open()
        merged.insert_pdf(bert_doc, from_page=0, to_page=1)
        merged.insert_pdf(sl, from_page=0, to_page=0)
        merged.save(str(mixed))
    mout = tmp / "mixed-vi"
    proc = cli(mixed, mout, "--ignore-cache")
    check(proc.returncode == 0, f"dịch tài liệu trộn xong (mã {proc.returncode})")
    n = stub_count(log)
    proc = cli(mixed, mout, "--rebuild")
    res = result_of(mout)
    check(
        proc.returncode == 0 and res["proxy_stats"]["llm_items"] == 0 and stub_count(log) == n and res.get("image_pages") == [3],
        f"dựng lại tài liệu trộn: 0 lần gọi LLM ({res['proxy_stats']})",
    )
    kinds = {(r["page"], r["kind"]) for r in parmap.read_map(mout)["paragraphs"]}
    check(
        {p for p, k in kinds if k == "body"} == {1, 2} and {p for p, k in kinds if k == "image"} == {3},
        "bản đồ sau dựng lại vẫn đủ body và image",
    )
    check(not leftovers(mout) and not leftovers(out), "không còn thư mục tạm")


def test_pending_cases(check, tmp_path):
    """The core's "affected pages" rule on the case set shared with the app's `pendingChanges` (apps/desktop/src/state/edits.test.ts)."""
    tmp = tmp_path
    data = json.loads((REPO / "packages" / "contracts" / "fixtures" / "pending-changes-cases.json").read_text(encoding="utf-8"))
    for i, case in enumerate(data["cases"]):
        d = tmp / f"pending-{i}"
        d.mkdir()
        records = [{**r, "dst_raw": case.get("records_override", {}).get(r["id"], r["dst_raw"])} for r in data["records"]]
        memory = TranslationMemory()
        first = {}
        for r in records:
            first.setdefault(r["source_key"], r)
        for key, out in data["memory"].items():
            memory.put(key, first[key]["src_raw"], out)
        write_overrides(
            d,
            {oid: {"source_key": o["source_key"], "src_text": "", "translation": o["translation"]} for oid, o in case["overrides"].items()},
        )
        if case["user_terms"]:
            write_user_glossary(d, [tuple(t) for t in case["user_terms"]])
        (d / edits.APPLIED_FILE).write_text(
            json.dumps({edits.norm(s): {"source": s, "target": t} for s, t in case["applied_terms"]}, ensure_ascii=False), encoding="utf-8"
        )
        exp = case["expected"]
        keys = edits.pending_keys(d, records, memory)
        want = set(exp["edited_keys"]) | set(exp["restored_keys"]) | set(exp["term_keys"])
        check(keys == want, f"{case['name']}: khóa {sorted(keys)} (cần {sorted(want)})")
        check(
            edits.affected_pages(d, records, memory) == set(exp["pages"]),
            f"{case['name']}: trang {sorted(edits.affected_pages(d, records, memory))} (cần {exp['pages']})",
        )


@pytest.mark.slow
def test_rebuild_by_page(check, stub_llm, book, tmp_path):
    """Per-page rebuild on a two-part book: the stub attaches each run's tag to the translations to show which pages ran again."""
    tmp = tmp_path
    tagfile = tmp / "book-tag.txt"
    tag = lambda t: tagfile.write_text(t, encoding="utf-8")  # noqa: E731
    tag("ZALPHA")
    stub = stub_llm(log=True, tag_file=tagfile, terms=[book.late_term, book.first_terms[1]])
    log, cli = stub.log, make_cli(stub.url)
    pdf = book.pdf
    out = tmp / "book-vi"
    run = lambda *extra: cli(pdf, out, *extra)  # noqa: E731
    check(run("--pages", "1-2", "--no-toc").returncode == 0, "dịch trang 1–2")
    tag("ZBETA")
    check(run("--append", "--pages", "3-4", "--no-toc").returncode == 0, "dịch thêm trang 3–4")
    mono = out / book.out_name("mono")
    base = result_of(out)
    texts = lambda: [page_text(mono, i) for i in range(4)]  # noqa: E731
    t0 = texts()
    recs = parmap.read_map(out)["paragraphs"]
    p1 = next(
        r
        for r in recs
        if r["page"] == 1
        and r["kind"] == "body"
        and len(r["src_raw"]) > 150
        and "{v" not in r["src_raw"]
        and r["dst_raw"].startswith("[VI]")
    )
    p3 = next(
        r
        for r in recs
        if r["page"] == 3
        and r["kind"] == "body"
        and len(r["src_raw"]) > 150
        and "{v" not in r["src_raw"]
        and r["dst_raw"].startswith("[VI]")
        and r["source_key"] != p1["source_key"]
    )
    pages_with = lambda key: sorted({r["page"] for r in recs if r["source_key"] == key})  # noqa: E731
    edit = lambda r, mark: {  # noqa: E731
        r["id"]: {"source_key": r["source_key"], "src_text": r["src_text"], "translation": r["dst_raw"].replace("[VI]", mark, 1)}
    }
    hashes = {p.name: sha(p) for p in out.glob("*.pdf")}
    n = stub_count(log)

    # edit one paragraph on page 1: only pages containing that source text run again; pages 3–4 stay unchanged
    write_overrides(out, edit(p1, "[SUATAY]"))
    tag("ZGAMMA")
    proc = run("--rebuild")
    res = result_of(out)
    want_pages = pages_with(p1["source_key"])
    check(
        proc.returncode == 0 and res.get("rebuilt_pages") == edits_pages_spec(want_pages),
        f"chỉ trang chứa đoạn sửa và trang kề chạy lại (rebuilt_pages {res.get('rebuilt_pages')}, cần {want_pages}) "
        f"{proc.stderr[-200:] if proc.returncode else ''}",
    )
    t1 = texts()
    check("SUATAY" in t1[0], "trang 1 mang chữ đã sửa")
    check(t1[2] == t0[2] and t1[3] == t0[3] and "ZBETA" in t1[2], "trang 3–4 giữ nguyên chữ (mã ZBETA còn nguyên)")
    check(
        res["proxy_stats"]["llm_items"] == 0 and res["pages"] == "1-4" and res["rebuild"] is True,
        f"không gọi LLM, pages vẫn 1-4 ({res['proxy_stats']['llm_items']}, {res['pages']})",
    )
    check(
        len(res["segments"]) == 2 and res["segments"] == base["segments"] and res["first_run"] == base["first_run"],
        "segments và first_run giữ nguyên qua dựng lại",
    )
    check(
        res["book_rev"] == base["book_rev"] + 1 and parmap.read_map(out)["book_rev"] == res["book_rev"],
        "book_rev tăng và khớp paragraphs.json",
    )
    check({p.name: sha(p) for p in out.glob("*.pdf")} != hashes, "PDF đã được thay")
    check(page_count_is(mono, book.pages), "PDF dịch vẫn đủ trang")
    check(
        all(r["dst_raw"].startswith("[VI]") for r in parmap.read_map(out)["paragraphs"] if r["page"] in (3, 4))
        and len(parmap.read_map(out)["paragraphs"]) == len(recs),
        "bản đồ vẫn đủ đoạn, đoạn trang 3–4 giữ nguyên",
    )
    check(not leftovers(out), f"không còn thư mục tạm ({leftovers(out)})")

    # edit one more paragraph on page 3: only the page containing it runs again; page 1 does not, because its edit is already applied
    items = json.loads((out / edits.OVERRIDES_FILE).read_text(encoding="utf-8"))["items"]
    items.update(edit(p3, "[SUATAYC]"))
    write_overrides(out, items)
    tag("ZDELTA")
    proc = run("--rebuild")
    res = result_of(out)
    check(
        proc.returncode == 0 and res.get("rebuilt_pages") == edits_pages_spec(pages_with(p3["source_key"])),
        f"chỉ trang 3 và trang kề chạy lại ({res.get('rebuilt_pages')}, cần {pages_with(p3['source_key'])})",
    )
    t2 = texts()
    check("SUATAYC" in t2[2] and t2[0] == t1[0], "trang 1 không chạy lại, trang 3 có chữ sửa")

    # restore the machine translation for the paragraph on page 1: page 1 runs again and afterwards nothing is pending
    items = json.loads((out / edits.OVERRIDES_FILE).read_text(encoding="utf-8"))["items"]
    items.pop(p1["id"])
    write_overrides(out, items)
    tag("ZEPS")
    proc = run("--rebuild")
    res = result_of(out)
    t3 = texts()
    check(
        proc.returncode == 0 and "SUATAY" not in t3[0] and t3[2] == t2[2],
        f"khôi phục: trang 1 chạy lại và mất chữ sửa (rebuilt_pages {res.get('rebuilt_pages')})",
    )
    n = stub_count(log)
    before = {p.name: sha(p) for p in out.glob("*.pdf")}
    proc = run("--rebuild")
    res = result_of(out)
    check(
        proc.returncode == 0 and res.get("rebuilt_pages") == "" and res["proxy_stats"]["llm_items"] == 0 and stub_count(log) == n,
        f"không còn thay đổi chờ: dựng lại không chạy BabelDOC ({res.get('rebuilt_pages')!r})",
    )
    check(
        {p.name: sha(p) for p in out.glob("*.pdf")} == before and res["rebuild"] is True and res["pages"] == "1-4",
        "PDF giữ nguyên khi không có gì để dựng lại",
    )
    check(
        list(res["first_run"].items()) == list(base["first_run"].items()),
        "không có gì để dựng lại: first_run của cuốn sách giữ nguyên, cùng thứ tự khóa",
    )

    # a term that only occurs on pages 3–4: only those pages run again
    write_user_glossary(out, [(book.late_term, "mảnh từ")])
    tag("ZZETA")
    proc = run("--rebuild")
    res = result_of(out)
    t4 = texts()
    rebuilt = res.get("rebuilt_pages") or ""
    check(
        proc.returncode == 0 and rebuilt != "" and set(rebuilt.replace("-", ",").split(",")) <= {"2", "3", "4"},
        f"thuật ngữ chỉ ở trang 3–4: chỉ các trang đó (và trang kề) chạy lại ({rebuilt})",
    )
    check(
        t4[0] == t3[0] and res["proxy_stats"]["llm_items"] > 0,
        f"trang 1 giữ nguyên, các đoạn chứa thuật ngữ gọi LLM ({res['proxy_stats']['llm_items']})",
    )
    check(
        bool(edits.load_applied(out)) and edits.changed_terms(edits.load_user_glossary(out), edits.load_applied(out)) == [],
        "thuật ngữ đã được ghi nhận là áp",
    )
    proc = run("--rebuild")
    check(result_of(out).get("rebuilt_pages") == "", "dựng lại lần nữa: không còn gì")

    # paragraph map lost: rebuild every translated page, as before
    (out / "paragraphs.json").unlink()
    tag("ZETA2")
    proc = run("--rebuild")
    res = result_of(out)
    t5 = texts()
    check(
        proc.returncode == 0 and "rebuilt_pages" not in res and res["pages"] == "1-4" and "SUATAYC" in t5[2],
        f"không có bản đồ: mọi trang đã dịch chạy lại (mã {proc.returncode}) {proc.stderr[-200:] if proc.returncode else ''}",
    )
    check(
        parmap.read_map(out) is not None and parmap.read_map(out)["book_rev"] == res["book_rev"], "bản đồ mới cùng book_rev với result.json"
    )
    check(len(res["segments"]) == 2, "segments vẫn hai phần")

    # append then rebuild: first_run and segments are correct
    tag("ZTHETA")
    check(run("--append", "--pages", "5-6", "--no-toc").returncode == 0, "dịch thêm trang 5–6")
    res = result_of(out)
    check(
        len(res["segments"]) == 3 and res["pages"] == "1-6" and res["first_run"]["model"] == base["first_run"]["model"],
        "ba phần sau khi thêm",
    )
    write_overrides(
        out,
        edit(
            next(
                r
                for r in parmap.read_map(out)["paragraphs"]
                if r["page"] == 5
                and r["kind"] == "body"
                and len(r["src_raw"]) > 150
                and "{v" not in r["src_raw"]
                and r["dst_raw"].startswith("[VI]")
            ),
            "[SUATAYE]",
        ),
    )
    proc = run("--rebuild")
    res = result_of(out)
    check(
        proc.returncode == 0
        and len(res["segments"]) == 3
        and res["pages"] == "1-6"
        and "SUATAYE" in "".join(page_text(mono, i) for i in range(4, 6)),
        "dựng lại sau khi thêm: segments và pages đúng, chữ sửa ở trang 5",
    )
    shutil.rmtree(out, ignore_errors=True)


def edits_pages_spec(pages: list[int], translated: tuple[int, ...] = (1, 2, 3, 4)) -> str:
    """Normalized page string of the rebuilt pages: the affected pages plus the two adjacent translated pages (the source text of a
    paragraph that spans pages depends on the neighboring page)."""
    from twinlex.pages import to_spec

    return to_spec(sorted({q - 1 for p in pages for q in (p - 1, p, p + 1) if q in translated}))


def page_text(path: Path, index: int) -> str:
    import pymupdf

    with pymupdf.open(str(path)) as doc:
        return doc[index].get_text()


def page_count_is(path: Path, pages: int) -> bool:
    import pymupdf

    with pymupdf.open(str(path)) as doc:
        return len(doc) == pages
