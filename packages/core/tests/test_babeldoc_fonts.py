"""Test that BabelDOC's font table keeps only the retained fonts (packages/core/src/twinlex/babeldoc_fonts.py), that symbols still
make it into the PDF, and that a translation runs with only those fonts present.

  uv run pytest -q packages/core/tests/test_babeldoc_fonts.py

Checks: the metadata table holds exactly the retained fonts; every list of every family contains only retained fonts and is not empty; the
symbol font is in the "vi" fallback list; the eight Noto fonts have glyphs for every precomposed Vietnamese letter; common symbols (arrows,
operators, check marks, shapes, circled numbers) exist in the fallback font; an English PDF containing Han characters translates with a fake
LLM (fixture `stub_llm`, `--tag-file` inserts symbols into every translation) in an environment with only the retained fonts, an empty HOME
and the network blocked, and those symbols appear in the text of the translated PDF. That is, pdf2zh_next's child process also gets the
trimmed table, does not ask to download fonts, and does not drop symbols.
The translation part needs BabelDOC's fonts and models already in ~/.cache/babeldoc (marker `slow`).
"""

import json
import os
import subprocess
import sys
import unicodedata
from pathlib import Path

import pymupdf
import pytest

import twinlex  # noqa: F401  installs the finder that trims the font table before BabelDOC loads

# isort: split
from babeldoc.assets import assets
from babeldoc.assets.embedding_assets_metadata import ALL_FONT_FAMILY, EMBEDDING_FONT_METADATA, get_font_family

from support.paths import CORE
from twinlex import downloads
from twinlex.babeldoc_fonts import BASE_FONTS, JA_FONTS, KEEP_FONTS, ONLY_IN_JA_FONTS, SYMBOL_FONT, trim_font_tables

# Symbols common in technical papers and slides; ✔ ✗ ✘ ► are in no Source Han font, so they were already missing before the trimming.
SYMBOLS = "→←↑↓↔⇒⇐⇔≤≥≠≈≡∈∉⊂⊆∪∩∑∏√∞±×÷∀∃∂∇∫✓●○■□▲△▶★☆①②③④⑤•…‰°℃™©®"
INJECTED = "→≤∈≈✓●⋮∙"


def vietnamese_letters() -> list[str]:
    bases = "aăâeêioôơuưy"
    tones = ["", "̀", "́", "̉", "̃", "̣"]
    letters = {unicodedata.normalize("NFC", b + t) for b in bases for t in tones} | {"đ"}
    return sorted(letters | {c.upper() for c in letters})


def make_cjk_pdf(path: Path) -> None:
    doc = pymupdf.open()
    page = doc.new_page()
    text = (
        "The method was first described by Tanaka and Suzuki, who evaluated it on a corpus of scientific articles. "
        "Their results show that attention over the whole sequence improves translation quality on long documents."
    )
    page.insert_textbox(pymupdf.Rect(72, 72, 520, 200), text, fontsize=11, fontname="helv")
    page.insert_text((72, 230), "Tanaka 田中太郎 and Suzuki 鈴木一郎 (2019), 東京大学.", fontsize=11, fontname="china-s")
    page.insert_text((72, 245), "Kim 김민준 (2020), 서울대학교, reported the same.", fontsize=11, fontname="korea")
    page.insert_textbox(pymupdf.Rect(72, 260, 520, 400), text, fontsize=11, fontname="helv")
    doc.save(path)


def test_font_table(check) -> None:
    print("== bảng font")
    check(
        set(EMBEDDING_FONT_METADATA) == set(KEEP_FONTS), f"metadata đúng {len(KEEP_FONTS)} font giữ lại (có {len(EMBEDDING_FONT_METADATA)})"
    )
    stray = {n for family in ALL_FONT_FAMILY.values() for names in family.values() for n in names} - set(KEEP_FONTS)
    check(not stray, f"mọi họ font chỉ chứa font giữ lại (thừa: {sorted(stray)[:5]})")
    vi = get_font_family("vi")
    check(all(vi[k] for k in ("normal", "script", "fallback", "base")), f"họ cho vi đủ bốn loại: { {k: len(v) for k, v in vi.items()} }")
    empty = [(lang, kind) for lang, family in ALL_FONT_FAMILY.items() for kind, names in family.items() if not names]
    check(not empty, f"không họ nào có loại rỗng ({empty})")
    check(SYMBOL_FONT in vi["fallback"], f"{SYMBOL_FONT} nằm trong fallback của vi ({vi['fallback']})")


def test_japanese_fonts(check, tmp_path: Path) -> None:
    vi = get_font_family("vi")
    print("== font tiếng Nhật (phương án C: SourceHanSansJP Regular và Bold)")
    jp = ("SourceHanSansJP-Regular.ttf", "SourceHanSansJP-Bold.ttf")
    check(all(n in KEEP_FONTS and n in EMBEDDING_FONT_METADATA for n in jp), "KEEP_FONTS và metadata có hai font JP")
    check(
        vi["fallback"][:2] == list(jp) and vi["fallback"].index("GoNotoKurrent-Regular.ttf") > 1,
        f"fallback của vi: JP đứng trước GoNotoKurrent ({vi['fallback']})",
    )
    normal = vi["normal"]
    check(
        normal.index(jp[0]) < normal.index(SYMBOL_FONT) and normal.index("NotoSans-Regular.ttf") < normal.index(jp[0]),
        f"normal của vi: Noto trước JP, JP trước SourceHanSansCN ({normal})",
    )
    from types import SimpleNamespace

    from babeldoc.format.pdf.document_il.utils.fontmap import FontMapper

    mapper = FontMapper(SimpleNamespace(primary_font_family=None, lang_out="vi"))
    regular, bold = pymupdf.Font("helv"), pymupdf.Font("hebo")
    chosen = lambda font, ch: (mapper.map(font, ch) or SimpleNamespace(font_id=None)).font_id  # noqa: E731
    check(
        chosen(regular, "直") == jp[0] and chosen(regular, "の") == jp[0],
        f"chữ Nhật thường (kanji, kana) vẽ bằng JP-Regular ({chosen(regular, '直')}, {chosen(regular, 'の')})",
    )
    check(
        chosen(bold, "直") == jp[1] and chosen(bold, "の") == jp[1],
        f"chữ Nhật đậm vẽ bằng JP-Bold ({chosen(bold, '直')}, {chosen(bold, 'の')})",
    )
    check(
        chosen(regular, "ạ") == "NotoSans-Regular.ttf"
        and chosen(bold, "ạ") == "NotoSans-Bold.ttf"
        and chosen(regular, "e") == "NotoSans-Regular.ttf",
        "chữ Việt và Latin vẫn vẽ bằng Noto (thường và đậm)",
    )
    serif = pymupdf.Font("tiro")
    check(chosen(serif, "ạ") == "NotoSerif-Regular.ttf", "chữ Việt có chân vẫn Noto Serif")
    check(all(chosen(regular, c) in (jp[0], SYMBOL_FONT) for c in "→≤∈✓●"), "ký hiệu rơi xuống font Source Han (JP hoặc CN) như trước")
    jdoc = pymupdf.open()
    page = jdoc.new_page(width=300, height=200)
    for y, (name, fontfile, text) in enumerate((("reg", jp[0], "直海骨令のカタカナ"), ("bold", jp[1], "直海骨令のカタカナ"))):
        page.insert_font(fontname=name, fontfile=str(assets.get_font_and_metadata(fontfile)[0]))
        page.insert_text((20, 40 + 40 * y), text, fontname=name, fontsize=14)
    jpdf = tmp_path / "jp.pdf"
    jdoc.save(jpdf)
    reread = pymupdf.open(jpdf)
    got = reread[0].get_text()
    check(
        unicodedata.normalize("NFKC", got).replace("\n", "") == "直海骨令のカタカナ" * 2,
        f"kanji và kana thường và đậm vẽ vào PDF, không mất ký tự ({got!r})",
    )
    names = {f[3] for f in reread[0].get_fonts()}
    check(names == {"Source Han Sans JP Regular", "Source Han Sans JP Bold"}, f"PDF nhúng đúng hai font JP ({sorted(names)})")


def test_table_without_the_japanese_fonts(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    """Until a Japanese document is translated the three fonts are not on the machine: a table that lists them would make BabelDOC download
    them before every translation. A copy of the original module is trimmed, since the one in memory already is."""
    import importlib.util

    def fresh():
        spec = importlib.util.find_spec("babeldoc.assets.embedding_assets_metadata")
        module = importlib.util.module_from_spec(importlib.util.spec_from_file_location("untrimmed_metadata", spec.origin))
        module.__spec__.loader.exec_module(module)
        return module

    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("USERPROFILE", str(tmp_path))
    module = fresh()
    trim_font_tables(module)
    trim_font_tables(module)  # repeatable, also on a table that no longer has the Japanese fonts
    assert set(module.EMBEDDING_FONT_METADATA) == set(BASE_FONTS)
    listed = {n for family in module.ALL_FONT_FAMILY.values() for names in family.values() for n in names}
    assert listed <= set(BASE_FONTS)
    assert module.get_font_family("vi")["fallback"] == ["GoNotoKurrent-Regular.ttf", SYMBOL_FONT]

    folder = downloads.JAPANESE_FONTS.folder()
    folder.mkdir(parents=True)
    for file in downloads.JAPANESE_FONTS.files:
        with open(folder / file.name, "wb") as f:
            f.truncate(file.size)
    trim_font_tables(module)
    assert set(module.EMBEDDING_FONT_METADATA) == set(BASE_FONTS)
    module = fresh()
    trim_font_tables(module)
    assert set(module.EMBEDDING_FONT_METADATA) == set(KEEP_FONTS)


def test_characters_only_the_japanese_fonts_have() -> None:
    """BabelDOC drops a character no font has, without a word. The pattern that makes the pipeline download the Japanese fonts for an
    English document must cover everything the shipped fonts lack, private-use codes aside."""

    def characters(names) -> set[int]:
        return {c for n in names for c in pymupdf.Font(fontfile=str(assets.get_font_and_metadata(n)[0])).valid_codepoints()}

    lost = characters(JA_FONTS) - characters(BASE_FONTS)
    uncovered = [chr(c) for c in sorted(lost) if unicodedata.category(chr(c)) != "Co" and not ONLY_IN_JA_FONTS.search(chr(c))]
    assert not uncovered, uncovered[:40]
    assert all(ONLY_IN_JA_FONTS.search(name) for name in ("𠮷田", "山﨑")) and not ONLY_IN_JA_FONTS.search("山崎 髙橋 → \ue000")


def test_symbols(check) -> None:
    vi = get_font_family("vi")
    print("== ký hiệu")
    fallback = [pymupdf.Font(fontfile=str(assets.get_font_and_metadata(n)[0])) for n in vi["fallback"]]
    lost = [c for c in SYMBOLS if not any(f.has_glyph(ord(c)) for f in fallback)]
    check(not lost, f"font fallback có đủ {len(SYMBOLS)} ký hiệu hay gặp (thiếu: {''.join(lost)})")


def test_vietnamese_glyphs(check) -> None:
    print("== glyph tiếng Việt")
    letters = vietnamese_letters()
    for name in [n for n in KEEP_FONTS if n.startswith("Noto")]:
        path, _ = assets.get_font_and_metadata(name)
        font = pymupdf.Font(fontfile=str(path))
        missing = [c for c in letters if not font.has_glyph(ord(c))]
        check(not missing, f"{name}: đủ {len(letters)} chữ (thiếu: {''.join(missing)})")


@pytest.mark.slow
def test_translate_with_kept_fonts_only(check, stub_llm, tmp_path: Path) -> None:
    print("== dịch PDF có chữ Hán khi chỉ có các font giữ lại, HOME rỗng, chặn mạng")
    tmp = tmp_path
    bundle = tmp / "babeldoc-assets"
    (bundle / "fonts").mkdir(parents=True)
    for name in BASE_FONTS:
        path, _ = assets.get_font_and_metadata(name)
        (bundle / "fonts" / name).symlink_to(path)
    real_cache = Path.home() / ".cache" / "babeldoc"
    for sub in ("cmap", "tiktoken"):
        (bundle / sub).symlink_to(real_cache / sub, target_is_directory=True)
    models = tmp / "home" / ".cache" / "babeldoc" / "models"  # downloaded on first use, not part of the bundle
    models.parent.mkdir(parents=True)
    models.symlink_to(real_cache / "models", target_is_directory=True)
    pdf = tmp / "cjk-names.pdf"
    make_cjk_pdf(pdf)
    tag = tmp / "tag.txt"
    stub = stub_llm(tag_file=tag)
    closed = "http://127.0.0.1:9"
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(tmp / "home"),
        "OPENAI_API_KEY": "stub",
        "HF_HUB_OFFLINE": "1",
        "NO_PROXY": "127.0.0.1,localhost",
        "HTTPS_PROXY": closed,
        "HTTP_PROXY": closed,
        "ALL_PROXY": closed,
        "TWINLEX_BABELDOC_ASSETS": str(bundle),
        "TWINLEX_IMAGE_OCR": "rapid",  # as on Windows and Linux
    }
    out = tmp / "out"
    tag.write_text(INJECTED, encoding="utf-8")
    proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "twinlex.cli",
            "translate",
            str(pdf),
            "--out",
            str(out),
            "--model",
            "openai/stub",
            "--api-base",
            stub.url,
            "--no-figure-labels",  # there are no figures, and off macOS it would first download the OCR models
        ],
        env=env,
        capture_output=True,
        text=True,
        timeout=600,
        cwd=CORE,
    )
    result = json.loads((out / "result.json").read_text(encoding="utf-8")) if (out / "result.json").is_file() else {}
    check(proc.returncode == 0 and result.get("status") == "ok", f"dịch xong (rc={proc.returncode}, status={result.get('status')})")
    log = proc.stdout + proc.stderr
    asked = [line for line in log.splitlines() if "not found or corrupted, downloading" in line or "Downloading fonts" in line]
    check(not asked, f"BabelDOC không đòi tải font ({asked[:2]})")
    mono = next(out.glob("*.vi.mono.pdf"), None)
    text = "".join(page.get_text() for page in pymupdf.open(mono)) if mono else ""
    dropped = [c for c in INJECTED if c not in text]
    names = [n for n in ("田中太郎", "東京大学", "김민준", "서울대학교") if n not in unicodedata.normalize("NFKC", text)]
    check(not names, f"tên tiếng Nhật và tiếng Hàn còn đủ chữ (mất: {names})")
    check(mono is not None and not dropped, f"ký hiệu LLM chèn vào có trong PDF dịch (mất: {''.join(dropped)})")
    if proc.returncode:
        print(log[-2000:])
