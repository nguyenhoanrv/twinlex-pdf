//! What is changed in the PDF before BabelDOC reads it.

use std::path::Path;

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use mupdf::{Colorspace, Matrix, TextPageFlags};
use tempfile::TempDir;

use crate::file_errors::open_pdf;
use crate::source::hidden_text::{buried, lift};
use crate::source::math_rules::fill;

const SHORT: &str = "q 1 0 0 1 100 100 cm [] 0 d 0 J 0.398 w 0 0 m 20 0 l S Q";

/// A PDF with one page for each content stream; `resources` makes what they use.
pub(super) fn write_pdf(path: &Path, size: [i64; 2], contents: &[&str], resources: impl Fn(&mut Document) -> Dictionary) {
    let mut document = Document::with_version("1.5");
    let pages = document.new_object_id();
    let resources = resources(&mut document);
    let kids: Vec<Object> = contents
        .iter()
        .map(|content| {
            let content = document.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
            let page = dictionary! { "Type" => "Page", "Parent" => pages, "Contents" => content };
            document.add_object(page).into()
        })
        .collect();
    let (count, [width, height]) = (kids.len() as i64, size);
    let tree = dictionary! {
        "Type" => "Pages", "Kids" => kids, "Count" => count, "Resources" => resources,
        "MediaBox" => vec![0.into(), 0.into(), width.into(), height.into()],
    };
    document.objects.insert(pages, tree.into());
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    document.trailer.set("Root", catalog);
    document.save(path).unwrap();
}

pub(super) fn font(name: &str) -> Dictionary {
    dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => name }
}

fn with_font(name: &str, contents: &[&str]) -> (TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("rules.pdf");
    write_pdf(&path, [300, 300], contents, |_| dictionary! { "Font" => dictionary! { "F1" => font(name) } });
    (folder, path)
}

fn content_of(path: &Path, page: u32) -> String {
    let document = Document::load(path).unwrap();
    String::from_utf8(document.get_page_content(document.get_pages()[&page])).unwrap()
}

fn picture_of(path: &Path, page: i32) -> Vec<u8> {
    let page = open_pdf(path).unwrap().load_page(page).unwrap();
    page.to_pixmap(&Matrix::new_scale(4.0, 4.0), &Colorspace::device_rgb(), false, true).unwrap().samples().to_vec()
}

#[test]
fn a_short_rule_becomes_a_filled_rectangle_that_looks_the_same() {
    let red = format!("1 0 0 RG {SHORT}");
    let (_folder, path) = with_font("ABCDEF+CMSY10", &[&red, SHORT]);
    let before = picture_of(&path, 0);
    assert_eq!(fill(&path, Some(&[0].into())).unwrap(), 1, "only on the pages that are translated");
    let content = content_of(&path, 1);
    assert!(content.contains("0.398 w q 1 0 0 rg 0 -0.199000 20.000000 0.398 re f Q Q"), "{content}");
    assert_eq!(picture_of(&path, 0), before);
    assert!(content_of(&path, 2).contains("l S"));
}

#[test]
fn other_lines_and_documents_without_tex_math_are_left_alone() {
    let others = [
        "q [] 0 d 0 J 0.398 w 0 0 m 200 0 l S Q",                 // the frame of a table
        "q [3] 0 d 0 J 0.398 w 0 0 m 20 0 l S Q",                 // dashed
        "q [] 0 d 0 J 0.398 w 0 0 m 0 20 l S Q",                  // vertical
        "q /CS0 CS 1 SC [] 0 d 0 J 0.398 w 0 0 m 20 0 l S Q",     // a colour the fill cannot be told from
        "q /G0 gs [] 0 d 0 J 0.398 w 0 0 m 20 0 l S Q (broken Tj", // a stream that cannot be read
    ];
    for (name, contents) in [("CMSY10", &others[..]), ("Helvetica", &[SHORT])] {
        let (_folder, path) = with_font(name, contents);
        let before = std::fs::read(&path).unwrap();
        assert_eq!(fill(&path, None).unwrap(), 0);
        assert!(std::fs::read(&path).unwrap() == before, "the file is not written");
    }
}

const TEXT: &str = "BT 3 Tr /F0 12 Tf 1 0 0 1 20 100 Tm (Scanned words) Tj ET";
const IMAGE: &str = "q 300 0 0 200 0 0 cm /Im0 Do Q";

/// A page with a picture over all of it and the given content stream; `form` is what `/OCR Do` draws.
fn scan(content: &str, form: &str) -> (TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scan.pdf");
    write_pdf(&path, [300, 200], &[content], |document| {
        let picture = dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        };
        let picture = document.add_object(Stream::new(picture, vec![0xff]));
        let fonts = dictionary! { "F0" => font("Helvetica") };
        let form_of = dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 300.into(), 200.into()],
            "Resources" => dictionary! { "Font" => fonts.clone() },
        };
        let form = document.add_object(Stream::new(form_of, form.as_bytes().to_vec()));
        dictionary! { "Font" => fonts, "XObject" => dictionary! { "Im0" => picture, "OCR" => form } }
    });
    (folder, path)
}

fn words_of(path: &Path) -> Vec<(String, [i32; 4])> {
    let page = open_pdf(path).unwrap().load_page(0).unwrap();
    let words = page.to_text_page(TextPageFlags::empty()).unwrap().words();
    words.into_iter().map(|word| (word.text, [word.bounds.x0, word.bounds.y0, word.bounds.x1, word.bounds.y1].map(|v| v as i32))).collect()
}

#[test]
fn hidden_text_is_lifted_above_the_picture() {
    for (content, form) in [
        (format!("q /OCR Do Q {IMAGE}"), TEXT),
        (format!("{TEXT} {IMAGE}"), ""),
        (format!("q {TEXT} Q {IMAGE}"), ""),
        (format!("q {TEXT} {IMAGE} Q"), ""),
        (format!("1 0 0 1 0 0 cm {TEXT} {IMAGE}"), ""),
    ] {
        let (_folder, path) = scan(&content, form);
        let (words, picture) = (words_of(&path), picture_of(&path, 0));
        assert_eq!(words.len(), 2, "{content}");
        assert_eq!(buried(&path, None).unwrap(), [0].into(), "{content}");
        assert_eq!(lift(&path, &[0].into()).unwrap(), 1, "{content}");
        assert!(buried(&path, None).unwrap().is_empty(), "{content}");
        assert!(words_of(&path) == words && picture_of(&path, 0) == picture, "{content}");
    }
}

#[test]
fn text_that_can_be_seen_is_not_buried() {
    for content in [
        format!("{IMAGE} {TEXT}"),                                          // already on top
        format!("{TEXT} {IMAGE} {}", TEXT.replace("3 Tr", "0 Tr")),         // a page that also draws visible text is no plain scan
        format!("{TEXT} {}", IMAGE.replace("300 0 0 200", "60 0 0 40")),    // a small picture covers nothing
    ] {
        let (_folder, path) = scan(&content, "");
        assert!(buried(&path, None).unwrap().is_empty(), "{content}");
    }
    let (_folder, path) = scan(&format!("{TEXT} {IMAGE}"), "");
    assert!(buried(&path, Some(&[].into())).unwrap().is_empty(), "only the asked pages");
}

/// Drawing the picture first would also scale the text.
#[test]
fn a_change_of_state_between_keeps_the_order() {
    let (_folder, path) = scan(&format!("{TEXT} 300 0 0 200 0 0 cm /Im0 Do"), "");
    assert_eq!(lift(&path, &[0].into()).unwrap(), 0);
    assert_eq!(buried(&path, None).unwrap(), [0].into());
}
