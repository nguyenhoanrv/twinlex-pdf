//! The `annotate` command on PDFs made here.

use std::fs;
use std::path::{Path, PathBuf};

use mupdf::color::AnnotationColor;
use mupdf::pdf::{PdfAnnotationType};
use mupdf::{Rect, Size};
use serde_json::{Value, json};
use twinlex_contracts::notes::Side;

use super::support::{TEXT_PDF, contracts};
use crate::commands::annotate::annotate;
use crate::pdf_store;

const YELLOW: [u8; 3] = [255, 205, 0];
const BLUE: [u8; 3] = [56, 132, 255];
const RED: [u8; 3] = [240, 68, 56];
const GREEN: [u8; 3] = [52, 168, 83];

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, content: &Value) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content.as_str().map_or_else(|| content.to_string(), str::to_owned)).unwrap();
        path
    }

    /// Two empty pages of 600 x 800, the first turned by `rotation`.
    fn pdf(&self, rotation: i32) -> PathBuf {
        let mut document = pdf_store::new();
        for i in 0..2 {
            let mut page = document.new_page(Size::new(600.0, 800.0)).unwrap();
            if i == 0 {
                page.set_rotation(rotation).unwrap();
            }
        }
        let path = self.path("doc.pdf");
        document.save(path.to_str().unwrap()).unwrap();
        path
    }
}

#[derive(Debug)]
struct Note {
    text: String,
    author: String,
    color: [u8; 3],
    /// Around all its marks, on the page as shown.
    area: [f32; 4],
    marks: usize,
}

fn notes(pdf: &Path, page: i32) -> Vec<Note> {
    let document = pdf_store::open(pdf.to_str().unwrap()).unwrap();
    let page = document.load_pdf_page(page - 1).unwrap();
    let read = |note: mupdf::pdf::PdfAnnotation| {
        assert_eq!(note.r#type().unwrap(), PdfAnnotationType::Highlight);
        let Some(AnnotationColor::Rgb { red, green, blue }) = note.color().unwrap() else { panic!("no color") };
        let corners: Vec<_> = note.quad_points().unwrap().iter().flat_map(|quad| [quad.ul, quad.ur, quad.ll, quad.lr]).collect();
        let edge = |of: fn(f32, f32) -> f32, start, axis: fn(&mupdf::Point) -> f32| corners.iter().map(axis).fold(start, of);
        Note {
            text: note.contents().unwrap().unwrap_or_default().to_owned(),
            author: note.author().unwrap().unwrap_or_default().to_owned(),
            color: [red, green, blue].map(|part| (part * 255.0).round() as u8),
            area: [
                edge(f32::min, f32::MAX, |p| p.x),
                edge(f32::min, f32::MAX, |p| p.y),
                edge(f32::max, f32::MIN, |p| p.x),
                edge(f32::max, f32::MIN, |p| p.y),
            ],
            marks: corners.len() / 4,
        }
    };
    page.annotations().map(read).collect()
}

fn is_at(note: &Note, area: [f32; 4]) -> bool {
    note.area.iter().zip(area).all(|(found, wanted)| (found - wanted).abs() < 0.5)
}

fn highlight(id: &str, color: &str, side: &str, page: u32, rects: Value) -> Value {
    json!({"id": id, "color": color, "side": side, "page": page, "rects": rects, "text": "x", "offset": 0})
}

fn with(mut highlight: Value, extra: Value) -> Value {
    highlight.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    highlight
}

fn file(highlights: Value) -> Value {
    json!({"version": 2, "highlights": highlights})
}

fn sample(folder: &Folder) -> PathBuf {
    let paragraphs = json!([
        {"id": "p1", "page": 1, "src_box": [0.05, 0.1, 0.9, 0.2], "dst_boxes": [[0.06, 0.11, 0.8, 0.19], [0.06, 0.2, 0.8, 0.25]]},
        {"id": "p2", "page": 1, "src_box": [0.1, 0.3, 0.5, 0.4], "dst_boxes": [[0.1, 0.3, 0.5, 0.4]]},
        {"id": "p3", "page": 2, "src_box": [0.1, 0.1, 0.5, 0.2], "dst_boxes": []},
    ]);
    folder.write("paragraphs.json", &json!({"version": 1, "paragraphs": paragraphs}));
    folder.write(
        "notes.json",
        &file(json!([
            with(highlight("h1", "yellow", "src", 1, json!([[0.1, 0.1, 0.3, 0.12], [0.1, 0.5, 0.3, 0.52]])),
                json!({"paragraph_id": "p1", "note": " Ghi chú tiếng Việt: đây là ý chính "})),
            with(highlight("h2", "blue", "dst", 1, json!([[0.3, 0.3, 0.4, 0.32]])), json!({"paragraph_id": "p1"})),
            with(highlight("h3", "red", "src", 1, json!([[0.1, 0.31, 0.2, 0.32]])),
                json!({"paragraph_id": "p2", "needs_review": true, "note": "  "})),
            with(highlight("h4", "green", "dst", 2, json!([[0.1, 0.1, 0.2, 0.12]])), json!({"paragraph_id": "p3"})),
            with(highlight("h5", "yellow", "src", 2, json!([[0.1, 0.1, 0.2, 0.12]])), json!({"paragraph_id": "p3", "note": "trang 2"})),
        ])),
    )
}

#[test]
fn highlights_are_drawn_on_their_own_side_and_over_the_paragraph_on_the_other() {
    let folder = Folder::new();
    let (pdf, file, out) = (folder.pdf(0), sample(&folder), folder.path("out/annotated.pdf"));
    assert_eq!(annotate(&pdf, &file, Side::Src, &out, None).unwrap(), json!({"annotations": 5, "skipped": []}));
    let first = notes(&out, 1);
    assert_eq!(first.len(), 3);
    assert_eq!((first[0].text.as_str(), first[0].author.as_str()), ("Ghi chú tiếng Việt: đây là ý chính", "twinlex"));
    assert!(first[0].color == YELLOW && first[0].marks == 2 && is_at(&first[0], [60.0, 80.0, 180.0, 416.0]), "{first:?}");
    assert!(first[1].color == BLUE && is_at(&first[1], [30.0, 80.0, 540.0, 160.0]), "the whole paragraph: {first:?}");
    assert!(first[2].color == RED && first[2].text.is_empty() && is_at(&first[2], [60.0, 240.0, 300.0, 320.0]), "{first:?}");
    let second = notes(&out, 2);
    assert_eq!(second.iter().map(|note| (note.color, note.text.as_str())).collect::<Vec<_>>(), [(GREEN, ""), (YELLOW, "trang 2")]);

    assert_eq!(annotate(&pdf, &file, Side::Dst, &out, None).unwrap()["annotations"], 5);
    let first = notes(&out, 1);
    assert!(first[0].marks == 2 && is_at(&first[0], [36.0, 88.0, 480.0, 200.0]), "both boxes of the paragraph: {first:?}");
    assert!(first[1].color == BLUE && is_at(&first[1], [180.0, 240.0, 240.0, 256.0]), "{first:?}");
    assert!(is_at(&notes(&out, 2)[1], [60.0, 80.0, 300.0, 160.0]), "no box in the translation: the one of the original");
    assert!(!fs::read_dir(out.parent().unwrap()).unwrap().any(|entry| entry.unwrap().path().extension().unwrap() == "tmp"));
}

#[test]
fn on_a_turned_page_the_marks_cover_the_same_text() {
    // The box on the page as stored, and where it is on the page as shown after each turn.
    let stored = [0.1, 0.2, 0.3, 0.25];
    for (rotation, shown, area) in [
        (90, [0.75, 0.1, 0.8, 0.3], [600.0, 60.0, 640.0, 180.0]),
        (180, [0.7, 0.75, 0.9, 0.8], [420.0, 600.0, 540.0, 640.0]),
        (270, [0.2, 0.7, 0.25, 0.9], [160.0, 420.0, 200.0, 540.0]),
    ] {
        let folder = Folder::new();
        let (pdf, out) = (folder.pdf(rotation), folder.path("out.pdf"));
        let paragraphs = json!([{"id": "p", "page": 1, "src_box": stored, "dst_boxes": [stored]}]);
        let map = folder.write("map.json", &json!({"version": 1, "paragraphs": paragraphs}));
        let file = folder.write(
            "notes.json",
            &file(json!([
                highlight("as shown", "yellow", "src", 1, json!([shown])),
                with(highlight("whole", "yellow", "dst", 1, json!([[0.1, 0.1, 0.2, 0.2]])), json!({"paragraph_id": "p"})),
            ])),
        );
        annotate(&pdf, &file, Side::Src, &out, Some(&map)).unwrap();
        for note in notes(&out, 1) {
            assert!(is_at(&note, area), "{rotation}: {note:?}");
        }
        // In the file the corners of a mark are named on the page as stored, as text runs there.
        let document = pdf_store::open(out.to_str().unwrap()).unwrap();
        let page = document.find_page(0).unwrap();
        let note = page.get_dict("Annots").unwrap().unwrap().get_array(0).unwrap().unwrap();
        let corners = note.get_dict("QuadPoints").unwrap().unwrap();
        let corners: Vec<f32> = (0..8).map(|i| corners.get_array(i).unwrap().unwrap().as_float().unwrap().round()).collect();
        assert_eq!(corners, [60.0, 640.0, 180.0, 640.0, 60.0, 600.0, 180.0, 600.0], "{rotation}");
    }
}

#[test]
fn a_damaged_highlight_is_skipped_with_a_reason_and_the_others_are_drawn() {
    let folder = Folder::new();
    let (pdf, out) = (folder.pdf(0), folder.path("out.pdf"));
    sample(&folder);
    let good = json!([[0.1, 0.1, 0.2, 0.2]]);
    let page = |id: &str, page: Value| json!({"id": id, "color": "yellow", "side": "src", "page": page, "rects": good});
    let file = folder.write(
        "bad.json",
        &file(json!([
            "chuỗi",
            page("a", json!(9)),
            page("b", json!("1")),
            page("c", json!(0)),
            page("d", json!(true)),
            page("e", json!(1.5)),
            page("f", json!(-1)),
            {"id": "g", "side": "src", "page": 1, "rects": good},
            highlight("h", "pink", "src", 1, good.clone()),
            with(highlight("i", "yellow", "src", 1, json!([[0.5, 0.5, 0.4, 0.4]])), json!({"paragraph_id": "khong-co"})),
            with(highlight("j", "yellow", "src", 1, json!([["x", 0, 1, 1], [0.1, 0.1, 0.5]])), json!({"paragraph_id": "p1"})),
            highlight("k", "yellow", "src", 1, json!([[-1, -1, 2, 2]])),
            with(highlight("l", "yellow", "src", 1, json!([good[0], good[0], good[0]])), json!({"note": "x".repeat(5000), "text": 42})),
        ])),
    );
    let report = annotate(&pdf, &file, Side::Src, &out, None).unwrap();
    assert_eq!(report["annotations"], 3, "{report}");
    let reasons: Vec<[&str; 2]> =
        report["skipped"].as_array().unwrap().iter().map(|skip| ["id", "reason"].map(|key| skip[key].as_str().unwrap())).collect();
    assert_eq!(
        reasons,
        [
            ["#0", "mục sai dạng"],
            ["a", "trang 9 ngoài tài liệu"],
            ["b", "trang '1' ngoài tài liệu"],
            ["c", "trang 0 ngoài tài liệu"],
            ["d", "trang True ngoài tài liệu"],
            ["e", "trang 1.5 ngoài tài liệu"],
            ["f", "trang -1 ngoài tài liệu"],
            ["g", "màu None không hợp lệ (cần yellow, blue, red, green)"],
            ["h", "màu 'pink' không hợp lệ (cần yellow, blue, red, green)"],
            ["i", "không có hình chữ nhật hay đoạn tương ứng"],
        ]
    );
    let drawn = notes(&out, 1);
    assert!(is_at(&drawn[0], [30.0, 80.0, 540.0, 160.0]), "no sound box: the whole paragraph");
    assert!(is_at(&drawn[1], [0.0, 0.0, 600.0, 800.0]), "a box past the page ends at its edge");
    assert!(drawn[2].marks == 3 && drawn[2].text.len() == 5000);
}

#[test]
fn a_file_of_another_version_or_shape_is_refused() {
    let folder = Folder::new();
    let (pdf, out) = (folder.pdf(0), folder.path("out.pdf"));
    for (content, reason) in [
        (json!("{không json"), "không phải JSON"),
        (json!([]), "sai dạng"),
        (json!({"version": 2}), "không có danh sách highlights"),
        (json!({"version": 1, "highlights": []}), "có phiên bản 1,"),
        (json!({"version": "2", "highlights": []}), "có phiên bản '2',"),
        (json!({"highlights": []}), "có phiên bản None,"),
    ] {
        let file = folder.write("notes.json", &content);
        let refused = annotate(&pdf, &file, Side::Src, &out, None).unwrap_err().to_string();
        assert!(refused.contains(reason), "{refused}");
    }
    assert!(annotate(&pdf, &folder.path("khong-co.json"), Side::Src, &out, None).is_err());
    let empty = folder.write("notes.json", &file(json!([])));
    assert!(annotate(&folder.path("khong-co.pdf"), &empty, Side::Src, &out, None).is_err());
    assert!(!out.exists());
    assert_eq!(annotate(&pdf, &empty, Side::Src, &out, None).unwrap(), json!({"annotations": 0, "skipped": []}));
    assert!(out.is_file(), "no highlight: the PDF as it was");
}

#[test]
fn with_a_broken_map_only_highlights_of_this_side_are_drawn() {
    let folder = Folder::new();
    let (pdf, file) = (folder.pdf(0), sample(&folder));
    folder.write("paragraphs.json", &json!("{hỏng"));
    let report = annotate(&pdf, &file, Side::Src, &folder.path("out.pdf"), None).unwrap();
    assert_eq!((&report["annotations"], report["skipped"].as_array().unwrap().len()), (&json!(2), 3));
}

/// The files every reader of notes is tested with (packages/contracts).
#[test]
fn files_of_the_corpus_are_read_as_the_python_core_reads_them() {
    let folder = Folder::new();
    let (map, out) = (contracts("corpus/paragraphs/current.json"), folder.path("out.pdf"));
    let read = |file: &str| annotate(TEXT_PDF.as_ref(), &contracts(file), Side::Src, &out, Some(&map));
    let skip = |id: &str, reason: &str| json!({"id": id, "reason": reason});
    let nothing = "không có hình chữ nhật hay đoạn tương ứng";
    let others = [skip("h2", nothing), skip("h3", "trang 3 ngoài tài liệu"), skip("h4", "trang 3 ngoài tài liệu")];
    for (name, first) in [
        ("fractional-page", Some("trang 1.5 ngoài tài liệu")),
        ("missing-created-at", None),
        ("negative-page", Some("trang -1 ngoài tài liệu")),
        ("offset-below-minus-one", None),
        ("three-number-box", Some(nothing)),
        ("unknown-color", Some("màu 'purple' không hợp lệ (cần yellow, blue, red, green)")),
        ("unknown-key", None),
        ("unknown-side", Some(nothing)),
        ("unknown-top-key", None),
    ] {
        let skipped: Vec<Value> = first.map(|reason| skip("h1", reason)).into_iter().chain(others.clone()).collect();
        let report = read(&format!("corpus-invalid/notes/{name}.json")).unwrap();
        assert_eq!(report, json!({"annotations": u8::from(first.is_none()), "skipped": skipped}), "{name}");
    }
    let report = read("corpus/notes/readable/one-broken-item.json").unwrap();
    assert_eq!(report, json!({"annotations": 1, "skipped": others}));
    assert!(read("corpus-invalid/notes/version-string.json").is_err());
    assert!(read("corpus/notes/readable/v1.json").is_err());
}

/// The size of a page that is shown turned.
#[test]
fn a_turned_page_is_shown_turned() {
    let folder = Folder::new();
    let document = pdf_store::open(folder.pdf(90).to_str().unwrap()).unwrap();
    assert_eq!(document.load_pdf_page(0).unwrap().bounds().unwrap(), Rect::new(0.0, 0.0, 800.0, 600.0));
}
