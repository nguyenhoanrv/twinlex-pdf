//! Figures: pictures in a page with text, whose labels are translated.

use mupdf::pdf::PdfDocument;
use mupdf::{Image, Point, Rect, Size};
use serde_json::{Value, json};
use twinlex_engine::drawing::Run;
use twinlex_engine::pdf_store;

use crate::documents::{Folder, Results, add_pages, open};
use crate::drawing::PageText;
use crate::pictures::{SANS, draw_on_last, fixture, photograph, picture_of, run};
use crate::stub::Stub;

const DIAGRAM: Rect = Rect { x0: 72.0, y0: 420.0, x1: 342.0, y1: 600.0 };
const LISTING: Rect = Rect { x0: 72.0, y0: 620.0, x1: 342.0, y1: 720.0 };
const LOGO: Rect = Rect { x0: 500.0, y0: 30.0, x1: 600.0, y1: 54.0 };
const LABELS: [&str; 3] = ["Output Probabilities", "Feed Forward Layer", "Input Embedding"];

/// Three coloured boxes, each with its label, and a number beside them.
fn diagram() -> Image {
    let size = Size::new(540.0, 360.0);
    let mut drawn = pdf_store::new();
    drawn.new_page(size).unwrap();
    draw_on_last(&mut drawn, |canvas| {
        canvas.fill(&Rect::new(0.0, 0.0, size.width, size.height), [1.0; 3]);
        for (row, label) in LABELS.into_iter().enumerate() {
            let y = 30.0 + 110.0 * row as f32;
            canvas.fill(&Rect::new(110.0, y, 470.0, y + 70.0), [0.95, 0.8, 0.5]);
            canvas.text(&Run::new(label, Point::new(130.0, y + 45.0), 28.0, SANS, [0.0; 3])).unwrap();
        }
        canvas.text(&Run::new("0.5", Point::new(30.0, 330.0), 26.0, SANS, [0.0; 3])).unwrap();
    });
    photograph(&drawn)
}

/// The second page of `text.pdf` with a diagram, a photographed listing and a logo, then the first one.
fn paper() -> PdfDocument {
    let mut document = pdf_store::new();
    add_pages(&mut document, &fixture("text"), 1..2);
    let code = [
        (20.0, 40.0, 24.0, "SELECT * FROM users"),
        (20.0, 80.0, 24.0, "WHERE id > 5"),
        (20.0, 120.0, 24.0, "ORDER BY name DESC"),
        (20.0, 160.0, 24.0, "LIMIT 5"),
    ];
    let listing = picture_of(Size::new(540.0, 200.0), &code);
    let (diagram, logo) = (diagram(), picture_of(Size::new(200.0, 48.0), &[(20.0, 36.0, 32.0, "JOURNAL")]));
    draw_on_last(&mut document, |canvas| {
        for (image, place) in [(&diagram, DIAGRAM), (&listing, LISTING), (&logo, LOGO)] {
            canvas.image(image, &place).unwrap();
        }
    });
    add_pages(&mut document, &fixture("text"), 0..1);
    document
}

fn text_in(results: &Results, place: Rect) -> String {
    let page = open(&results.translated()).load_page(0).unwrap();
    PageText::read(&page).unwrap().spans_in(&place).into_iter().map(|span| span.text).collect::<Vec<_>>().join(" ")
}

fn labels_of(results: &Results) -> Vec<Value> {
    results.records().into_iter().filter(|record| LABELS.contains(&record["src_text"].as_str().unwrap())).collect()
}

#[test]
fn the_labels_of_a_figure_are_translated() {
    let (paper, provider) = (Folder::of("paper", &paper()), Stub::default().start());
    run(&paper, &provider).succeed();
    let (results, result) = (paper.results(), paper.results().result());
    let drawn = result["figures"]["drawn"].as_array().unwrap();
    assert!(drawn.len() == 1 && drawn[0]["page"] == 1, "{}", result["figures"]);
    let inside = text_in(&results, DIAGRAM);
    for label in LABELS {
        assert!(inside.contains(&format!("[VI] {label}")), "{label}: {inside}");
    }
    assert!(!inside.contains("0.5"), "a number stays in the picture: {inside}");
    assert_eq!((text_in(&results, LISTING), text_in(&results, LOGO)), (String::new(), String::new()), "code and a logo have no labels");
    assert!(results.pages()[0].contains("[VI] The router makes mistakes") && results.pages()[1].contains("Sparse Routing"));
    let labels = labels_of(&results);
    assert_eq!(labels.len(), 3, "the reader can edit them");
    results.assert_tidy();

    let sent = provider.count();
    results.edit(&[(&labels[0], "Nhãn SUATAY")]);
    run(&paper, &provider).args(&["--rebuild"]).succeed();
    let inside = text_in(&results, DIAGRAM);
    assert!(inside.contains("SUATAY") && inside.contains("[VI] Input Embedding"), "{inside}");
    assert_eq!(provider.count(), sent, "the labels are not paid for again");

    let off = Folder::of("paper", &open(&paper.pdf));
    run(&off, &provider).args(&["--no-figure-labels"]).succeed();
    assert!(off.results().result()["figures"].is_null() && text_in(&off.results(), DIAGRAM).is_empty());
}

/// The run ends, as it does for any text, and the next one pays only for what is missing.
#[test]
fn a_figure_is_translated_by_the_next_run_when_the_provider_fails() {
    let folder = Folder::of("paper", &paper());
    let failing = Stub { fails_at: Some("Feed Forward"), ..Stub::default() }.start();
    let table = folder.write("terms.csv", "source,target,tgt_lng\nrouter,bộ định tuyến,vi\n");
    let ended = run(&folder, &failing).file("--glossary", &table).run();
    assert_eq!((ended.code, &ended.last()["type"]), (Some(1), &json!("error")), "{}", ended.stderr);
    assert!(!folder.results().translated().exists());
    let provider = Stub::default().start();
    run(&folder, &provider).file("--glossary", &table).succeed();
    let asked = provider.requests().join("\n");
    assert!(asked.contains("Feed Forward") && !asked.contains("The router makes mistakes"), "{asked}");
    assert!(text_in(&folder.results(), DIAGRAM).contains("[VI] Feed Forward Layer"));
}

#[test]
fn a_label_whose_answer_is_cut_stays_in_the_picture() {
    let folder = Folder::of("paper", &paper());
    run(&folder, &Stub { cut: Some("Feed Forward"), ..Stub::default() }.start()).succeed();
    let inside = text_in(&folder.results(), DIAGRAM);
    assert!(inside.contains("[VI] Output Probabilities") && !inside.contains("[VI] Feed"), "{inside}");
}
