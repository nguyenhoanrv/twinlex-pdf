"""Trim BabelDOC's font tables down to the English font family plus one symbol font, so the core does not have to ship (and does
not ask to download) 210 MB of Chinese, Japanese and Korean fonts.

The translation is Vietnamese, and BabelDOC's `get_font_family("vi")` already picks the EN family (Noto Sans, Noto Serif,
GoNotoKurrent as fallback). But on import, `embedding_assets_metadata` merges every language's fonts into each other's lists;
`FontMapper` opens every font in the list and `warmup()` checks that every font in `EMBEDDING_FONT_METADATA` is present before
each translation, and one missing file triggers a re-download of the whole set (without network it exits). Here the other fonts
are removed from those very tables, in place, because `assets.py` keeps references to them.

The EN family has almost no symbols: 0 arrows, 3 operators, 0 dingbats, 0 box-drawing characters. Before trimming, symbols the LLM
adds to the translation (→ ≤ ∈ ✓ ●) were drawn with the Source Han fonts in the merged "normal" list; without them BabelDOC drops
the symbols from the PDF silently. So `SourceHanSansCN-Regular` is kept (about 10 MB, it has the same symbol set as the other
Source Han fonts, plus simplified Chinese characters) and added to the "fallback" list of every family: `FontMapper` only uses a
"normal" font when weight and serif/sans-serif match, while a "fallback" font is used regardless of style. Symbols present in the
source PDF's own fonts are still drawn with the original font as before.

Remaining trade-off: symbols and Chinese characters in rebuilt paragraphs are always drawn with regular Source Han Sans (before, a
weight-matched serif variant); italics lose the LXGW WenKai font. `tools/build-core/build-core.py` copies fonts according to this
list. packages/core/tests/test_babeldoc_fonts.py checks that the symbols really end up in the PDF.

Japanese source: the translation is Vietnamese, so the Japanese text left over is only names, quotations and references kept
verbatim. `GoNotoKurrent` (Regular and Bold) already has both kana and kanji but draws kanji in Chinese shapes (直, 令, 刃, 骨). Per
the user's choice among the font options tried on 2026-11-27, `SourceHanSansJP-Regular` and `-Bold`
are added (about 11.3 MB): placed before `SourceHanSansCN-Regular` in the "normal" list (where `FontMapper` looks first for regular
text, and for bold text with the Bold variant) and before `GoNotoKurrent` in the "fallback" list. Vietnamese text and symbols keep
their fonts: Noto Sans/Serif come before JP in "normal" and have glyphs for Vietnamese; symbols still fall through to Source Han as
before.

`install()` is called from `twinlex/__init__.py` so the BabelDOC child process gets the trimmed tables too; see after_import.py.
"""

from .after_import import after_import

METADATA_MODULE = "babeldoc.assets.embedding_assets_metadata"
KEEP_FONTS = (
    "NotoSans-Regular.ttf",
    "NotoSans-Bold.ttf",
    "NotoSans-Italic.ttf",
    "NotoSans-BoldItalic.ttf",
    "NotoSerif-Regular.ttf",
    "NotoSerif-Bold.ttf",
    "NotoSerif-Italic.ttf",
    "NotoSerif-BoldItalic.ttf",
    "GoNotoKurrent-Regular.ttf",
    "GoNotoKurrent-Bold.ttf",
    "SourceHanSansCN-Regular.ttf",
    "SourceHanSansJP-Regular.ttf",
    "SourceHanSansJP-Bold.ttf",
)
SYMBOL_FONT = "SourceHanSansCN-Regular.ttf"
JP_FONTS = ("SourceHanSansJP-Regular.ttf", "SourceHanSansJP-Bold.ttf")


def trim_font_tables(module) -> None:
    """Keep only `KEEP_FONTS` in the metadata table and in every list of every font family, append `SYMBOL_FONT` to the end of the
    "fallback" list, and put the two JP fonts at the start of that list and before `SYMBOL_FONT` in the "normal" list.

    Safe to call repeatedly. Raises if BabelDOC renamed a font or if one kind of a family becomes empty (FontMapper would break
    there)."""
    metadata = module.EMBEDDING_FONT_METADATA
    missing = [name for name in KEEP_FONTS if name not in metadata]
    if missing:
        raise RuntimeError(
            f"BabelDOC không còn font {', '.join(missing)}: phiên bản mới đổi tên font, cập nhật KEEP_FONTS trong {__name__}"
        )
    for name in [n for n in metadata if n not in KEEP_FONTS]:
        del metadata[name]
    for lang, family in module.ALL_FONT_FAMILY.items():
        for kind, names in family.items():
            names[:] = [n for n in names if n in KEEP_FONTS and n not in JP_FONTS]
            if kind == "normal":  # before SourceHanSansCN-Regular (if the family has it): regular and bold Japanese use Japanese shapes
                at = names.index(SYMBOL_FONT) if SYMBOL_FONT in names else len(names)
                names[at:at] = JP_FONTS
            elif kind == "fallback":
                names[:0] = JP_FONTS  # before GoNotoKurrent
                if SYMBOL_FONT not in names:
                    names.append(SYMBOL_FONT)
            if not names:
                raise RuntimeError(
                    f"họ font {lang} của BabelDOC không còn font loại {kind} sau khi cắt: cập nhật KEEP_FONTS trong {__name__}"
                )


def install() -> None:
    """Trim the font tables as soon as BabelDOC loads them (right away if it already has)."""
    after_import(METADATA_MODULE, trim_font_tables)
