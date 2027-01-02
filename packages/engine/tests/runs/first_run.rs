//! A machine that has none of the files the app downloads, or only those the app ships.

use std::path::{Path, PathBuf};
use std::{fs, io};

use mupdf::pdf::PdfDocument;
use mupdf::shape::{Shape, TextboxOptions};
use mupdf::Rect;
use serde_json::{Value, json};
use twinlex_engine::cancel::CancellationToken;
use twinlex_engine::downloads;
use twinlex_engine::pdf_store;
use unicode_normalization::UnicodeNormalization;

use crate::command::Translate;
use crate::documents::Folder;
use crate::stub::Stub;

/// Nobody answers here: what goes out to the network fails at once. The calls to the gateway and to the stand-in stay on this machine, so
/// they must not go through a proxy, also when the system names no exceptions.
const CLOSED: &str = "http://127.0.0.1:9";
/// Symbols a model puts into its translation; the fonts of the text have none of them.
const SYMBOLS: &str = "→≤∈≈✓●⋮∙";
const CACHE: &str = ".cache/babeldoc";

pub const NO_NETWORK: [(&str, &str); 5] = [("HTTPS_PROXY", CLOSED), ("HTTP_PROXY", CLOSED), ("ALL_PROXY", CLOSED), ("NO_PROXY", ""), ("no_proxy", "")];

pub fn without_network(run: Translate, home: &Path) -> Translate {
    run.variables(&NO_NETWORK).variables(&[("HOME", home), ("USERPROFILE", home)])
}

/// The fonts the app ships: those of the engine's table, without the Japanese ones, which a Japanese document downloads.
pub fn shipped_fonts() -> Vec<String> {
    let table: Value = serde_json::from_str(include_str!("../../src/pipeline/fonts.json")).unwrap();
    let downloaded = downloads::JAPANESE_FONTS.files;
    let names = table["fonts"].as_object().unwrap().keys().filter(|name| downloaded.iter().all(|file| file.name != *name));
    names.cloned().collect()
}

/// Puts copies of files of this machine's cache into the one of `home`. No links: a test that writes to one would change the user's own file.
pub fn provide(home: &Path, folder: &str, names: &[String]) -> io::Result<()> {
    let (from, to): (PathBuf, PathBuf) = (std::env::home_dir().unwrap().join(CACHE).join(folder), home.join(CACHE).join(folder));
    fs::create_dir_all(&to)?;
    for name in names {
        fs::copy(from.join(name), to.join(name))?;
    }
    Ok(())
}

/// A page whose Chinese, Japanese and Korean names are written with fonts that are not in the file.
fn names_of_east_asia() -> PdfDocument {
    const PROSE: &str = "The method was first described by Tanaka and Suzuki, who evaluated it on a corpus of scientific articles. Their \
                         results show that attention over the whole sequence improves translation quality on long documents.";
    let utf16 = |text: &str| text.encode_utf16().map(|unit| format!("{unit:04X}")).collect::<String>();
    let line = |font: &str, y: u32, text: &str| format!("BT /{font} 11 Tf 72 {y} Td <{}> Tj ET\n", utf16(text));
    let content = line("GB", 612, "Tanaka 田中太郎 and Suzuki 鈴木一郎 (2019), 東京大学.") + &line("KR", 597, "Kim 김민준 (2020), 서울대학교, reported the same.");
    let font = |first: u32, name: &str, encoding: &str, ordering: &str| {
        let descendant = first + 1;
        format!(
            "{first} 0 obj <</Type/Font/Subtype/Type0/BaseFont/{name}/Encoding/{encoding}/DescendantFonts[{descendant} 0 R]>> endobj\n\
             {descendant} 0 obj <</Type/Font/Subtype/CIDFontType0/BaseFont/{name}/DW 1000/W[1 95 500]/CIDSystemInfo<</Registry(Adobe)\
             /Ordering({ordering})/Supplement 2>>/FontDescriptor<</Type/FontDescriptor/FontName/{name}/Flags 4/FontBBox[0 -200 1000 900]\
             /ItalicAngle 0/Ascent 880/Descent -120/CapHeight 880/StemV 80>>>> endobj\n"
        )
    };
    // Without a table of its objects; MuPDF makes one when it opens the file.
    let file = format!(
        "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj\n\
         3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R/Resources<</Font<</GB 5 0 R/KR 7 0 R>>>>>> endobj\n\
         4 0 obj <</Length {}>> stream\n{content}endstream endobj\n{}{}trailer <</Root 1 0 R/Size 9>>\n%%EOF\n",
        content.len(),
        font(5, "STSong-Light", "UniGB-UTF16-H", "GB1"),
        font(7, "HYSMyeongJo-Medium", "UniKS-UTF16-H", "Korea1"),
    );
    let mut document = pdf_store::from_bytes(file.as_bytes()).unwrap();
    let mut page = document.load_pdf_page(0).unwrap();
    let mut shape = Shape::new(&mut page).unwrap();
    for (top, bottom) in [(72.0, 200.0), (260.0, 400.0)] {
        let options = TextboxOptions { fontname: "helv".into(), fontsize: 11.0, ..TextboxOptions::default() };
        shape.insert_textbox(Rect::new(72.0, top, 520.0, bottom), PROSE, &options).unwrap();
    }
    shape.commit(&mut document, true).unwrap();
    document
}

/// The user reads what is missing, and nothing was paid for.
#[test]
fn a_first_translation_without_a_network_says_what_is_missing() {
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    let ended = without_network(Translate::with(&folder, &provider), folder.dir.path()).run();
    ended.assert_failed("doclayout_yolo_docstructbench_imgsz1024.onnx");
    assert_eq!((&ended.last()["code"], provider.count()), (&json!("asset_download"), 0));
    assert_eq!((&ended.events[0]["type"], &ended.events[0]["stage"]), (&json!("stage"), &json!("prepare")));
}

/// With the layout model downloaded and the fonts of the app, no character is lost and nothing more is asked of the network.
#[test]
fn the_shipped_fonts_draw_the_names_and_symbols_of_an_english_document() {
    let (folder, provider) = (Folder::of("names", &names_of_east_asia()), Stub { tag: SYMBOLS, ..Stub::default() }.start());
    let home = folder.beside("home");
    provide(&home, "fonts", &shipped_fonts()).unwrap();
    let (model, real) = (downloads::LAYOUT_MODEL, std::env::home_dir().unwrap());
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(downloads::ensure(&model, &real, &mut |_, _| {}, &CancellationToken::new())).unwrap();
    provide(&home, "models", &[model.files[0].name.to_owned()]).unwrap();
    without_network(Translate::with(&folder, &provider), &home).succeed();
    let plain = folder.results().text();
    let text: String = plain.nfkc().filter(|c| !c.is_whitespace()).collect(); // a name may go on in the next line
    for name in ["田中太郎", "東京大学", "김민준", "서울대학교"] {
        assert!(text.contains(name), "{name}: {text}");
    }
    assert!(SYMBOLS.chars().all(|symbol| plain.contains(symbol)), "{plain}");
}
