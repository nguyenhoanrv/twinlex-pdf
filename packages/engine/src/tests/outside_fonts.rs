//! PDFs whose Chinese, Japanese or Korean font is not in the file, as old Japanese papers often are: MuPDF needs a font of its own for them.

use std::path::PathBuf;

use lopdf::{Dictionary, dictionary};
use tempfile::TempDir;

use super::source::write_pdf;
use crate::page_text;
use crate::source_lang::{Detection, JAPANESE, detect_pages};

/// A page with `lines` in a font that the file only names.
fn page_in(name: &str, encoding: &str, ordering: &str, lines: &[&str]) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("outside.pdf");
    let hex = |text: &str| text.encode_utf16().map(|unit| format!("{unit:04X}")).collect::<String>();
    let line = |(n, text): (usize, &&str)| format!("BT /F1 14 Tf 72 {} Td <{}> Tj ET\n", 780 - 22 * n, hex(text));
    let content: String = lines.iter().enumerate().map(line).collect();
    write_pdf(&path, [595, 842], &[&content], |document| {
        let descriptor = document.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => name, "Flags" => 4, "ItalicAngle" => 0, "Ascent" => 880, "Descent" => -120,
            "CapHeight" => 880, "StemV" => 80, "FontBBox" => vec![0.into(), (-200).into(), 1000.into(), 900.into()],
        });
        let system: Dictionary = dictionary! {
            "Registry" => lopdf::Object::string_literal("Adobe"), "Ordering" => lopdf::Object::string_literal(ordering), "Supplement" => 2,
        };
        let descendant = document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType0", "BaseFont" => name, "DW" => 1000, "CIDSystemInfo" => system,
            "FontDescriptor" => descriptor,
        });
        let font = dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => name, "Encoding" => encoding, "DescendantFonts" => vec![descendant.into()],
        };
        dictionary! { "Font" => dictionary! { "F1" => font } }
    });
    (folder, path)
}

#[test]
fn a_japanese_document_without_its_font_is_japanese() {
    const LINES: [&str; 3] =
        ["本研究では、深層学習を用いた文書の翻訳手法を提案する。", "実験の結果、従来の方法より精度が向上した。", "田中太郎と鈴木一郎は東京大学の研究者である。"];
    let lines = LINES.repeat(10);
    let (_folder, path) = page_in("Ryumin-Light", "UniJIS-UTF16-H", "Japan1", &lines);
    let text = page_text::read(&path).unwrap();
    assert_eq!(text, [lines.join("\n")]);
    assert_eq!(detect_pages(&text, None), Detection::Language(JAPANESE));
}

#[test]
fn chinese_and_korean_names_are_read_without_their_fonts() {
    for (name, encoding, ordering, line) in
        [("STSong-Light", "UniGB-UTF16-H", "GB1", "北京大学"), ("HYSMyeongJo-Medium", "UniKS-UTF16-H", "Korea1", "서울대학교")]
    {
        let (_folder, path) = page_in(name, encoding, ordering, &[line]);
        assert_eq!(page_text::read(&path).unwrap(), [line], "{name}");
    }
}
