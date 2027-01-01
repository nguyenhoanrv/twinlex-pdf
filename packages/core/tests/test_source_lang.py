"""Test the core's source language: the CJK character definition, detection, language resolution, inheritance on rebuild and append, the
cache key, the CLI flag.

  uv run pytest -q packages/core/tests/test_source_lang.py

The last part runs one real translation through a fake LLM server (no API spend) on tools/golden/fixtures/ja.pdf, and on
samples/ja/jxiv-932.pdf when the sample with the right sha256 is present. The English PDF is tools/golden/fixtures/text.pdf; bert.pdf
remains only in the detection case with the `samples` marker.
"""

import json
import os
import subprocess
import sys
import types
from pathlib import Path

import pytest

from support.paths import CORE, FIXTURES, REPO
from twinlex import cjk, pipeline, source_lang
from twinlex.glossary import fingerprint
from twinlex.memory import TranslationMemory

FIXTURE = REPO / "packages" / "contracts" / "fixtures" / "source-lang-cases.json"
EN_PDF = FIXTURES / "text.pdf"
SHA256 = {
    "jxiv-932.pdf": "66fb49ca22e9171ef749a6b43f8c362bf8a7df06e9bf4b2155cdd9034f77a5d8",
    "jxiv-936.pdf": "9920821a203715890b870c1c1aedec38c02cdbbbc8992cdfe8f6f0ca8e54dda4",
    "jxiv-1746.pdf": "7a67a6d3783b2072596893bf2511068dd0b44a4057991982b54356ae9292fd14",
    "digital-guidebook.pdf": "4e374786cb30ac3b25cf0c476b2e5c81b21fba3c062fbdf9661a7bb2bd19a8a2",
}


def raises(fn, exc=Exception) -> str | None:
    try:
        fn()
    except exc as e:
        return str(e)
    return None


def test_cjk(check):
    check(cjk.strip_cjk_spaces("API の 設計") == "API の設計", "giữa kana và kanji xóa, giáp chữ Latin giữ")
    check(cjk.strip_cjk_spaces("我 々") == "我々", "々 là chữ CJK")
    check(
        cjk.strip_cjk_spaces("機械 翻訳 は GPT-4 を 使う。 次 に") == "機械翻訳は GPT-4 を使う。次に",
        "chuỗi hỗn hợp Latin, số, dấu câu toàn chiều rộng",
    )
    check(cjk.strip_cjk_spaces("第 １ 章") == "第１章", "chữ số toàn chiều rộng")
    check(cjk.strip_cjk_spaces("hello  world 123") == "hello  world 123", "văn bản Latin không đổi")
    check(cjk.strip_cjk_spaces("機械\n翻訳") == "機械\n翻訳", "xuống dòng thật không bị nối")
    check(
        all(cjk.is_cjk(c) for c in "漢ひカー々〆。．，、！？「」『』（）・﨑𠀋"),
        "phủ kanji, kana, ー, 々, 〆, dấu câu, kanji tương thích (﨑) và Ext B",
    )
    check(not any(cjk.is_cjk(c) for c in "aZ5 .,-é"), "Latin, số, dấu câu thường không phải CJK")
    check(cjk.join_cjk(["機械", "翻訳"]) == "機械翻訳", "nối hai mảnh CJK không dấu cách")
    check(cjk.join_cjk(["machine", "translation", "2024"]) == "machine translation 2024", "nối mảnh Latin bằng một dấu cách")
    check(cjk.join_cjk(["GPT-4", "を", "使う"]) == "GPT-4を使う", "giáp CJK ở một bên thì không dấu cách")
    check(cjk.join_cjk([" a ", "", " b"]) == "a b", "bỏ mảnh rỗng và khoảng trắng đầu cuối")
    check(cjk.FOREIGN_SCRIPT_RE.search("안녕") is not None and cjk.FOREIGN_SCRIPT_RE.search("abc") is None, "FOREIGN_SCRIPT_RE gồm Hangul")


def test_detection(check):
    cases = json.loads(FIXTURE.read_text(encoding="utf-8"))["cases"]
    for case in cases:
        check(source_lang.detect(case["text"]) == case["expect"], f"ca '{case['name']}' -> {case['expect']}")
    check(source_lang.detection(cases[-1]["text"]).ambiguous_cjk, "nhiều chữ Hán không có kana được đánh dấu ambiguous_cjk")
    found = source_lang.detect_pdf(EN_PDF)
    check(found.lang == "en", f"detect_pdf(text.pdf) = en ({found.lang})")
    found = source_lang.detect_pdf(FIXTURES / "ja.pdf")
    check(found.lang == "ja", f"detect_pdf(ja.pdf) = ja ({found.lang}, {found.letters} chữ)")
    check(
        source_lang.ocr_code("ja") == "jpn"
        and source_lang.vision_languages("ja") == ("ja-JP", "en-US")
        and source_lang.ocr_code("en") == "eng",
        "bảng mã OCR và Vision",
    )
    check(
        source_lang.from_ocr_code("jpn") == "ja" and raises(lambda: source_lang.from_ocr_code("vie"), ValueError) is not None,
        "from_ocr_code",
    )


@pytest.mark.samples
@pytest.mark.parametrize("name", list(SHA256))
def test_detection_ja_samples(check, sample, name):
    found = source_lang.detect_pdf(sample(f"ja/{name}", SHA256[name]))
    check(found.lang == "ja", f"detect_pdf({name}) = ja ({found.lang}, {found.letters} chữ)")


@pytest.mark.samples
def test_detection_bert(check, sample):
    found = source_lang.detect_pdf(sample("bert/bert.pdf"))
    check(found.lang == "en", f"detect_pdf(bert.pdf) = en ({found.lang})")


def make_pdf(path: Path, text: str | None) -> None:
    import pymupdf

    doc = pymupdf.open()
    page = doc.new_page()
    if text:
        page.insert_text((72, 72), text)
    doc.save(path)


def test_resolve(check, tmp_path):
    tmp = tmp_path
    logs: list[str] = []
    check(source_lang.resolve("ja", EN_PDF, log=logs.append) == ("ja", "chọn tay"), "chọn tay không đọc PDF")
    short = tmp / "short.pdf"
    make_pdf(short, "A short English line that is well under two hundred letters but over fifty characters long.")
    check(
        source_lang.resolve("auto", short, log=logs.append) == ("en", "mặc định") and any("quá ít chữ" in m.lower() for m in logs),
        "PDF có chữ mà quá ít: en và ghi log",
    )
    blank = tmp / "blank.pdf"
    make_pdf(blank, None)
    msg = raises(lambda: source_lang.resolve("auto", blank, ocr="skip", log=logs.append), source_lang.SourceLangError)
    check(msg is not None and "--source-lang" in msg, "scan không đọc được: báo lỗi rõ, yêu cầu chọn tay (OCR tắt)")
    msg = raises(lambda: source_lang.resolve("auto", blank, log=logs.append), source_lang.SourceLangError)
    check(msg is not None and "--source-lang" in msg, "scan trắng sau OCR nhanh: báo lỗi rõ, không âm thầm dùng en")


@pytest.mark.samples
def test_resolve_ja_sample(check, sample):
    logs: list[str] = []
    path = sample("ja/jxiv-932.pdf", SHA256["jxiv-932.pdf"])
    check(source_lang.resolve("auto", path, log=logs.append) == ("ja", "tự nhận"), "auto trên PDF Nhật = ja")
    check(source_lang.resolve("auto", path, "2-3", log=logs.append)[0] == "ja", "auto theo --pages")


def write_result(home: Path, **extra) -> None:
    home.mkdir(parents=True, exist_ok=True)
    (home / "result.json").write_text(json.dumps({"status": "ok", "finished_at": "2026-11-27T00:00:00+07:00", **extra}), encoding="utf-8")


def test_inherit(check, tmp_path):
    tmp = tmp_path
    progress = pipeline.Progress()
    pdf = EN_PDF
    ja_home, old_home = tmp / "book-ja", tmp / "book-old"
    write_result(ja_home, source_lang="ja")
    write_result(old_home)
    opts = lambda **kw: pipeline.TranslateOptions(**kw)  # noqa: E731
    resolve = lambda home, **kw: pipeline._resolve_source_lang(pdf, home, opts(**kw), progress)  # noqa: E731
    check(resolve(ja_home, rebuild=True) == "ja", "rebuild với auto lấy ja của bản cũ (không dò lại)")
    check(
        resolve(ja_home, append=True, out_dir=ja_home, pages="5") == "ja",
        "append với auto lấy ja dù PDF là tiếng Anh (trang mới toàn chữ Latin)",
    )
    check(resolve(old_home, rebuild=True) == "en", "result.json cũ không có khóa chạy như en")
    check(resolve(ja_home, rebuild=True, source_lang="ja") == "ja", "cờ truyền rõ trùng bản cũ thì qua")
    msg = raises(lambda: resolve(ja_home, append=True, source_lang="en"), RuntimeError)
    check(msg is not None and "tiếng Nhật" in msg, "append --source-lang en trên cuốn ja bị từ chối")
    check(resolve(tmp / "empty", rebuild=True) == "en", "chưa có bản dịch: để các bước sau báo lỗi của chúng (trả en)")
    check(resolve(None, append=True) == "en", "append thiếu --out: để run_append báo lỗi")


def test_cache_keys(check, tmp_path):
    tmp = tmp_path
    path = tmp / "translations.json"
    ja = TranslationMemory(path, source_lang="ja")
    ja.put("k", "src", "out")
    ja.save(force=True)
    check(json.loads(path.read_text(encoding="utf-8"))["source_lang"] == "ja", "translations.json ghi source_lang")
    check(not TranslationMemory(path, source_lang="en").load(), "bộ nhớ ja không nạp được cho lần chạy en")
    check(TranslationMemory(path, source_lang="ja").load(), "bộ nhớ ja nạp được cho lần chạy ja")
    legacy = tmp / "legacy.json"
    legacy.write_text(json.dumps({"version": 1, "model": "m", "items": {"k": {"src": "a", "out": "b"}}}), encoding="utf-8")
    check(TranslationMemory(legacy).load(), "file cũ không có khóa nạp được như en")
    check(not TranslationMemory(legacy, source_lang="ja").load(), "file cũ không có khóa không nạp được cho ja")
    en_fp = fingerprint(EN_PDF, None, None, "m", True)
    check(
        fingerprint(EN_PDF, None, None, "m", True, source_lang="en") == en_fp and "source_lang" not in en_fp,
        "dấu vân tay thuật ngữ en không đổi so với trước",
    )
    check(fingerprint(EN_PDF, None, None, "m", True, source_lang="ja") != en_fp, "dấu vân tay thuật ngữ ja khác en")
    from twinlex.config import Settings

    settings = Settings(model="m")
    out = tmp / "fp"
    out.mkdir()
    en_resume = pipeline._resume_fingerprint(EN_PDF, out, settings, pipeline.TranslateOptions(source_lang="en"), 10)
    ja_resume = pipeline._resume_fingerprint(EN_PDF, out, settings, pipeline.TranslateOptions(source_lang="ja"), 10)
    check("source_lang" not in en_resume and ja_resume.get("source_lang") == "ja", "dấu vân tay phần dở dang: en không có khóa, ja có")
    from twinlex.imagepage.translate import PageTranslator

    state = types.SimpleNamespace(llm=types.SimpleNamespace(model="m"), review_llm=types.SimpleNamespace(model="m"), review=True)
    blocks = [types.SimpleNamespace(id=1, label="text", marked="x")]
    keys = {lang: PageTranslator(state, None, source_lang=lang)._key(blocks) for lang in ("en", "ja")}
    check(keys["en"] != keys["ja"], "khóa cache trang ảnh khác nhau theo ngôn ngữ")


def test_cli(check):
    from twinlex import cli

    parser = cli.build_parser()
    args = parser.parse_args(["translate", "x.pdf", "--ocr-lang", "jpn"])
    check(cli._source_lang_arg(args) == "ja", "--ocr-lang jpn tương đương --source-lang ja")
    check(
        cli._source_lang_arg(parser.parse_args(["translate", "x.pdf", "--ocr-lang", "eng", "--source-lang", "en"])) == "en",
        "--ocr-lang eng cùng --source-lang en",
    )
    check(cli._source_lang_arg(parser.parse_args(["translate", "x.pdf"])) == "auto", "mặc định auto")
    try:
        cli._source_lang_arg(parser.parse_args(["translate", "x.pdf", "--ocr-lang", "jpn", "--source-lang", "en"]))
        check(False, "hai cờ khác nhau bị từ chối")
    except SystemExit as e:
        check("khác" in str(e), "hai cờ khác nhau bị từ chối")
    run = subprocess.run(
        [sys.executable, "-m", "twinlex.cli", "translate", str(EN_PDF), "--source-lang", "fr"], capture_output=True, text=True
    )
    check(run.returncode == 2 and "auto" in run.stderr, "--source-lang ngoài danh sách bị từ chối")
    run = subprocess.run(
        [sys.executable, "-m", "twinlex.cli", "translate", str(EN_PDF), "--ocr-lang", "vie"], capture_output=True, text=True
    )
    check(run.returncode == 2 and "chỉ hỗ trợ eng hoặc jpn" in run.stderr, "--ocr-lang ngoài eng/jpn bị từ chối")


@pytest.fixture(params=["fixture", pytest.param("jxiv-932", marks=pytest.mark.samples)])
def ja_pdf(request, sample) -> Path:
    if request.param == "jxiv-932":
        return sample("ja/jxiv-932.pdf", SHA256["jxiv-932.pdf"])
    return FIXTURES / "ja.pdf"


@pytest.mark.slow
def test_end_to_end(check, stub_llm, tmp_path, ja_pdf):
    """One real translation through a fake LLM server (Japanese source)."""
    pdf = ja_pdf
    stub = stub_llm()
    env = {**os.environ, "OPENAI_API_KEY": "stub"}
    out = tmp_path / "ja-vi"

    def run(*extra: str) -> subprocess.CompletedProcess:
        return subprocess.run(
            [
                sys.executable,
                "-m",
                "twinlex.cli",
                "translate",
                str(pdf),
                "--out",
                str(out),
                "--progress-json",
                "--model",
                "openai/stub",
                "--api-base",
                stub.url,
                "--env-file",
                os.devnull,
                *extra,
            ],
            capture_output=True,
            text=True,
            env=env,
            cwd=CORE,
            timeout=900,
        )

    first = run()
    result = json.loads((out / "result.json").read_text(encoding="utf-8")) if (out / "result.json").is_file() else {}
    check(
        first.returncode == 0 and result.get("source_lang") == "ja",
        f"auto trên PDF Nhật: result.json có source_lang=ja (rc {first.returncode}) {first.stderr[-300:] if first.returncode else ''}",
    )
    done = [json.loads(line) for line in first.stdout.splitlines() if line.strip()][-1]
    check(done["type"] == "done" and done["result"]["source_lang"] == "ja", "sự kiện done mang source_lang")
    check("Ngôn ngữ nguồn: tiếng Nhật (tự nhận)" in first.stderr, "log ghi ngôn ngữ nguồn")
    memory = json.loads((out / "translations.json").read_text(encoding="utf-8"))
    check(memory.get("source_lang") == "ja", "translations.json ghi source_lang=ja")
    ledger = [json.loads(line) for line in (out / "runs.jsonl").read_text(encoding="utf-8").splitlines()]
    check(ledger and ledger[-1].get("source_lang") == "ja", "runs.jsonl ghi source_lang=ja")
    rebuilt = run("--rebuild")
    result2 = json.loads((out / "result.json").read_text(encoding="utf-8"))
    check(rebuilt.returncode == 0 and result2.get("source_lang") == "ja", f"dựng lại với auto giữ ja (rc {rebuilt.returncode})")
    wrong = run("--rebuild", "--source-lang", "en")
    check(wrong.returncode != 0 and "tiếng Nhật" in wrong.stdout + wrong.stderr, "dựng lại với --source-lang en trên bản ja bị từ chối")
