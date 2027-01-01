//! Repairing headings, references and lists, on documents made here.
//!
//! The source page has a bold heading of 14 points that is only as wide as its English text, a paragraph, and a reference list whose addresses
//! are links with drawn underlines. The translation is drawn as BabelDOC lays it out: the Vietnamese heading at 9 points on two lines in the
//! narrow box, the references in one paragraph, the underlines left where they were and every link lost.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use mupdf::pdf::{LinkAction, PdfAction, PdfDestination, PdfDocument, PdfLink};
use mupdf::shape::{FinishOptions, PdfColor};
use mupdf::{DestinationKind, Point, Rect, Size};
use serde_json::{Value, json};

use super::support::Writer;
use crate::cancel::CancellationToken;
use crate::drawing::page_swap::{add_links, links};
use crate::drawing::page_text::Span;
use crate::drawing::{Canvas, Face, Faces, PageText, Run, place_of, wrap};
use crate::pdf_store;
use crate::retouch::{Options, Report, is_heading, is_reference_entry, is_reference_list, paragraphs_of, reference_rows, retouch};

const HEADING: &str = "Find affected keys";
const HEADING_VI: &str = "Tìm các khóa bị ảnh hưởng";
const BODY: &str = "When a server is added or removed, a fraction of data needs to be redistributed.";
const BODY_VI: &str = "Khi thêm hoặc xóa một máy chủ, một phần dữ liệu cần được phân phối lại cho các nút.";
const REFERENCES: [(&str, &str); 3] = [
    ("[1] Consistent hashing: ", "https://en.wikipedia.org/wiki/Consistent_hashing"),
    ("[2] Dynamo: Amazon's Key-value Store: ", "https://www.allthingsdistributed.com/files/amazon-dynamo-sosp2007.pdf"),
    ("[3] Cassandra: ", "http://www.cs.cornell.edu/Projects/ladis2009/papers/Lakshman-ladis2009.PDF"),
];
/// Where the references start.
const TOP: f32 = 260.0;
const PAGE: Size = Size { width: 612.0, height: 792.0 };
const SERIF: Face = Face { is_serif: true, is_bold: false };
const BLACK: [f32; 3] = [0.0; 3];
/// The one page most documents here have.
static FIRST: LazyLock<BTreeSet<usize>> = LazyLock::new(|| BTreeSet::from([0]));

fn underline(writer: &mut Writer, link: &Rect) {
    writer.shape(|shape| {
        shape.draw_line(Point::new(link.x0, link.y1 - 1.5), Point::new(link.x1, link.y1 - 1.5)).unwrap();
        shape.finish(&FinishOptions { color: Some(PdfColor::rgb(0.1, 0.2, 0.8)), width: 0.6, ..Default::default() }).unwrap();
    });
}

/// Writes the references with one entry on each line, and returns where the addresses are.
fn write_references(writer: &mut Writer) -> Vec<Rect> {
    let mut found = Vec::new();
    for (n, (label, url)) in REFERENCES.iter().enumerate() {
        let y = TOP + n as f32 * 16.0;
        let x = writer.text(72.0, y + 10.0, label, "tiro", 10.0);
        let end = writer.text(x, y + 10.0, url, "tiro", 10.0);
        found.push(Rect::new(x, y, end, y + 13.0));
    }
    found.iter().for_each(|link| underline(writer, link));
    found
}

/// Draws lines of Vietnamese (x, baseline, size, text).
fn draw(document: &mut PdfDocument, lines: &[(f32, f32, f32, &str)]) {
    let (faces, mut page) = (Faces::load().unwrap(), document.load_pdf_page(0).unwrap());
    let mut canvas = Canvas::new(document, &mut page, &faces).unwrap();
    for (x, y, size, text) in lines {
        canvas.text(&Run::new(*text, Point::new(*x, *y), *size, SERIF, BLACK)).unwrap();
    }
    canvas.commit().unwrap();
}

/// The lines of `text` in an area, with a line of 10 points at every 13.
fn laid_out(text: &str, area: &Rect) -> Vec<(f32, f32, f32, String)> {
    let faces = Faces::load().unwrap();
    let lines = wrap(text, |_| Some(area.x1 - area.x0), |text| faces.width(SERIF, text, 10.0)).unwrap();
    lines.into_iter().enumerate().map(|(n, line)| (area.x0, area.y0 + 10.0 + n as f32 * 13.0, 10.0, line)).collect()
}

fn save(document: &PdfDocument, path: &Path) {
    let mut bytes = Vec::new();
    document.write_to(&mut bytes).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn open(path: &Path) -> PdfDocument {
    pdf_store::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn change(path: &Path, change: impl FnOnce(&mut PdfDocument)) {
    let mut document = open(path);
    change(&mut document);
    save(&document, path);
}

fn place(document: &PdfDocument, area: &Rect) -> [f64; 4] {
    place_of(&document.load_pdf_page(0).unwrap(), area).unwrap()
}

struct Case {
    folder: tempfile::TempDir,
    source: PathBuf,
    output: PathBuf,
    records: Vec<Value>,
    /// Where the references are in the source.
    references: Rect,
}

impl Case {
    fn with_heading_size(size: f32) -> Self {
        let mut source = Writer::new(1, PAGE);
        let heading_end = source.text(72.0, 150.0, HEADING, "tibo", 14.0);
        source.text(72.0, 180.0, BODY, "tiro", 11.0);
        let addresses = write_references(&mut source);
        let links: Vec<PdfLink> = addresses
            .iter()
            .zip(REFERENCES)
            .map(|(bounds, (_, url))| PdfLink { bounds: *bounds, action: LinkAction::Action(PdfAction::Uri(url.into())) })
            .collect();
        let mut page = source.document.load_pdf_page(0).unwrap();
        assert_eq!(add_links(&mut source.document, &mut page, &links), 0);

        let mut output = Writer::new(1, PAGE);
        let body = Rect::new(72.0, 170.0, 540.0, 240.0);
        let references = Rect::new(72.0, TOP, addresses.iter().map(|link| link.x1).fold(0.0, f32::max), TOP + 48.0);
        let laid = Rect::new(72.0, TOP - 4.0, 540.0, TOP + 34.0);
        let merged = REFERENCES.map(|(label, url)| format!("{label}{url}")).join(" ");
        let (body_lines, reference_lines) = (laid_out(BODY_VI, &body), laid_out(&merged, &laid));
        let mut lines = vec![(72.0, 145.0, size, "Tìm các khóa bị ảnh"), (72.0, 145.0 + size * 1.3, size, "hưởng")];
        lines.extend(body_lines.iter().chain(&reference_lines).map(|(x, y, size, text)| (*x, *y, *size, &text[..])));
        draw(&mut output.document, &lines);
        addresses.iter().for_each(|link| underline(&mut output, link));

        let record = |n: usize, label: &str, from: Rect, to: Rect, text: &str, translation: &str| {
            json!({
                "id": format!("p1-0{n}-x"), "page": 1, "kind": "body", "layout_label": label,
                "src_box": place(&source.document, &from), "dst_boxes": [place(&source.document, &to)],
                "src_text": text, "dst_text": translation, "source_key": format!("k{n}"), "src_raw": text, "dst_raw": translation,
            })
        };
        let heading = Rect::new(72.0, 137.4, heading_end, 153.5);
        let records = vec![
            record(1, "title", heading, Rect::new(72.0, 145.0 - size, heading_end, 145.0 + size * 1.6), HEADING, HEADING_VI),
            record(2, "plain text", body, body, BODY, BODY_VI),
            record(3, "plain text", references, laid, &merged, &merged),
        ];
        let folder = tempfile::tempdir().unwrap();
        let (source_path, output_path) = (folder.path().join("book.pdf"), folder.path().join("book.vi.mono.pdf"));
        save(&source.document, &source_path);
        save(&output.document, &output_path);
        Self { folder, source: source_path, output: output_path, records, references }
    }

    fn new() -> Self {
        Self::with_heading_size(9.0)
    }

    fn run_with(&self, edited: &[&str]) -> (Vec<Value>, Report) {
        let mut records = self.records.clone();
        let edited: HashSet<String> = edited.iter().map(|key| (*key).to_owned()).collect();
        let options = Options { edited: &edited, others: &[], known: &FIRST, cancel: &CancellationToken::new(), progress: &|_, _| {} };
        let report = retouch(&self.source, &self.output, &mut records, &options).unwrap().unwrap();
        (records, report)
    }

    fn run(&self) -> (Vec<Value>, Report) {
        self.run_with(&[])
    }

    /// The pieces of text of the translation in an area.
    fn spans(&self, area: Rect) -> Vec<Span> {
        spans_in(&self.output, area)
    }

    fn heading(&self) -> Vec<Span> {
        self.spans(Rect::new(60.0, 120.0, 560.0, 168.0)).into_iter().filter(|span| span.font.contains("Bold")).collect()
    }
}

fn spans_in(path: &Path, area: Rect) -> Vec<Span> {
    PageText::read(&open(path).load_page(0).unwrap()).unwrap().spans_in(&area)
}

fn whole_text(path: &Path) -> String {
    let text = PageText::read(&open(path).load_page(0).unwrap()).unwrap();
    text.lines.iter().map(|line| line.text()).collect::<Vec<_>>().join("\n")
}

fn joined(spans: &[Span]) -> String {
    spans.iter().map(|span| &span.text[..]).collect()
}

#[test]
fn a_reference_list_has_numbered_entries_with_addresses() {
    for (text, expected) in [
        ("[1] Consistent hashing: https://en.wikipedia.org/wiki/Consistent_hashing", true),
        ("[1] A: https://a.org/x [2] B: www.b.com/y", true),
        ("See https://example.com for details.", false),
        ("The results [1] and [2] agree with earlier work at https://a.org and https://b.org.", false), // cites in a sentence
        ("[3] Smith, J. Distributed systems. 2007.", false),                                            // only inside a references section
        ("[1] A: https://a.org/x [3] B: www.b.com/y", false),
        ("[1] A: https://a.org/x [2] B has no link at all", false),
    ] {
        assert_eq!(is_reference_list(text), expected, "{text}");
    }
    assert!(!is_reference_list(&format!("[1] {}https://a.org", "long text ".repeat(50))), "far too long for one entry");
}

#[test]
fn a_reference_entry_has_a_year_an_address_or_a_number() {
    for (text, expected) in [
        ("Smith, J. and Lee, K. Distributed systems. ACM, 2007.", true),
        ("[3] Dynamo: Amazon's key-value store.", true),
        ("12. Vaswani et al. Attention is all you need.", true),
        ("Available at doi:10.1145/1294261.1294281", true),
        ("We thank the reviewers for their comments.", false),
        ("There were 20071 of them and 1799 others.", false),
    ] {
        assert_eq!(is_reference_entry(text), expected, "{text}");
    }
}

#[test]
fn a_references_section_has_a_title_of_its_own() {
    for (line, expected) in [
        ("References", true),
        ("7 References", true),
        ("Reference materials", true),
        ("Bibliography:", true),
        ("参考文献", true),
        ("Tài liệu tham khảo", true),
        ("References ........ 12", false),
        ("References to prior work are given below", false),
    ] {
        assert_eq!(is_heading(line), expected, "{line}");
    }
}

/// The names of the paragraphs found as references on a page with a bold "References", two entries without addresses and an appendix.
fn section(has_contents_entry: bool, has_columns: bool) -> Vec<String> {
    let x = if has_columns { 330.0 } else { 72.0 };
    let mut lines = Vec::new();
    if has_contents_entry {
        lines.push(("toc", "References", 72.0, 80.0, "tiro", "plain text"));
        lines.push(("pre", "Released in 2019 under a free licence.", 72.0, 100.0, "tiro", "plain text"));
    }
    if has_columns {
        lines.push(("left", "In 2019 we measured the latency of every node.", 72.0, 240.0, "tiro", "plain text"));
    }
    lines.extend([
        ("head", "References", x, 200.0, "tibo", "title"),
        ("e1", "Smith, J. Distributed systems. ACM, 2007.", x, 220.0, "tiro", "plain text"),
        ("e2", "Lee, K. Hashing at scale. VLDB, 2011.", x, if has_columns { 260.0 } else { 240.0 }, "tiro", "plain text"),
        ("app", "Appendix", x, 300.0, "tibo", "title"),
        ("after", "Proof of Lemma 1, first given in 2015.", x, 320.0, "tiro", "plain text"),
    ]);
    let (mut writer, mut records) = (Writer::new(1, PAGE), Vec::new());
    for (id, text, x, y, font, label) in lines {
        let end = writer.text(x, y, text, font, 10.0);
        let place = place(&writer.document, &Rect::new(x, y - 10.0, end, y + 3.0));
        records.push(json!({"id": id, "page": 1, "kind": "body", "layout_label": label, "src_box": place, "src_text": text}));
    }
    let rows = reference_rows(&writer.document, &paragraphs_of(&records), &[], &FIRST).unwrap();
    rows.into_iter().map(|row| records[row]["id"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn the_entries_of_a_references_section_are_found() {
    assert_eq!(section(false, false), ["e1", "e2"], "not the title, and not what follows the appendix");
    assert_eq!(section(true, false), ["e1", "e2"], "an entry of a contents page starts no section");
    assert_eq!(section(false, true), ["e1", "e2"], "the other column has no references");
}

/// A run that makes only page 3 of a book with "References" on page 1: what page 2 has decides whether page 3 still belongs to them.
#[test]
fn a_references_section_ends_on_a_page_of_another_run() {
    let mut writer = Writer::new(3, PAGE);
    writer.text(72.0, 200.0, "References", "tibo", 10.0);
    let record = |page: usize, label: &str, text: &str| {
        json!({"page": page, "kind": "body", "layout_label": label, "src_box": [0.1, 0.4, 0.9, 0.5], "src_text": text})
    };
    let own = [record(3, "plain text", "The method was first used in 2015 and is common now.")];
    let rows = |others: &[Value], known: &[usize]| {
        let known = known.iter().copied().collect();
        reference_rows(&writer.document, &paragraphs_of(&own), &paragraphs_of(others), &known).unwrap().len()
    };
    let (entry, chapter) = (record(1, "plain text", "Smith, J. ACM, 2007."), record(2, "title", "2 Methods"));
    assert_eq!(rows(&[entry.clone(), chapter], &[0, 1, 2]), 0, "another chapter began on page 2");
    assert_eq!(rows(std::slice::from_ref(&entry), &[0, 2]), 0, "page 2 is not translated: the section may have ended there");
    assert_eq!(rows(&[], &[2]), 0, "nor is the page with the title");
    assert_eq!(rows(&[entry, record(2, "plain text", "Lee, K. VLDB, 2011.")], &[0, 1, 2]), 1, "the list goes on");
}

#[test]
fn a_shrunk_heading_gets_its_size_back() {
    let case = Case::new();
    let (records, report) = case.run();
    assert_eq!(report.headings, [1]);
    let spans = case.heading();
    assert_eq!(joined(&spans), HEADING_VI, "on one line");
    assert!(spans.iter().all(|span| (span.size - 14.0).abs() < 0.1 && span.is_serif), "{spans:?}");
    assert!(!whole_text(&case.output).contains("bị ảnh\n"), "the small one is gone");
    let place = |record: &Value, index: usize| record["dst_boxes"][0][index].as_f64().unwrap();
    assert!(place(&records[0], 2) > case.records[0]["src_box"][2].as_f64().unwrap() + 0.05, "wider than the English heading");
    assert!(place(&records[0], 3) < case.records[1]["src_box"][1].as_f64().unwrap(), "above the next paragraph");
    assert_eq!(records[1], case.records[1]);
}

#[test]
fn a_heading_gets_smaller_or_longer_before_something_in_its_way() {
    let case = Case::new();
    change(&case.output, |document| {
        let (faces, mut page) = (Faces::load().unwrap(), document.load_pdf_page(0).unwrap());
        let mut canvas = Canvas::new(document, &mut page, &faces).unwrap();
        canvas.fill(&Rect::new(230.0, 128.0, 300.0, 152.0), [0.8; 3]);
        canvas.commit().unwrap();
    });
    assert_eq!(case.run().1.headings, [1]);
    let spans = case.heading();
    assert!(!spans.is_empty() && spans.iter().all(|span| span.bounds.x1 <= 230.0 && span.size >= 14.0 * 0.8 - 0.01), "{spans:?}");
    assert_eq!(joined(&spans).replace(' ', ""), HEADING_VI.replace(' ', ""));
}

#[test]
fn a_heading_close_to_its_size_is_left_alone() {
    let mut case = Case::with_heading_size(13.0);
    case.records.truncate(2);
    let before = std::fs::read(&case.output).unwrap();
    let (records, report) = case.run();
    assert_eq!((records, report), (case.records, Report::default()));
    assert_eq!(std::fs::read(&case.output).unwrap(), before);
}

#[test]
fn an_italic_heading_or_one_with_a_formula_is_left_alone() {
    let mut case = Case::new();
    let mut writer = Writer::new(1, PAGE);
    writer.document = open(&case.source);
    writer.text(212.0, 150.0, "x", "tiit", 14.0); // a variable on the line of the heading
    save(&writer.document, &case.source);
    case.records[0]["src_box"][2] = json!(0.5);
    assert_eq!(case.run().1.headings, [0_usize; 0]);
}

#[test]
fn references_look_as_in_the_source() {
    let case = Case::new();
    let (records, report) = case.run();
    assert_eq!(report.references, [1]);
    let lines = case.spans(case.references);
    let expected: Vec<&str> = REFERENCES.iter().flat_map(|(label, url)| [label.trim(), url]).collect();
    assert_eq!(joined(&lines).replace(' ', ""), expected.concat().replace(' ', ""), "one entry on each line");

    let document = open(&case.output);
    let page = document.load_pdf_page(0).unwrap();
    let addresses = links(&page).unwrap().into_iter().map(|link| match link.action {
        LinkAction::Action(PdfAction::Uri(uri)) => uri,
        other => panic!("{other:?}"),
    });
    assert_eq!(addresses.collect::<Vec<_>>(), REFERENCES.map(|(_, url)| url));
    // the lines BabelDOC left behind are gone; those of the source are there
    let strokes = page.drawings().unwrap().into_iter().filter(|drawing| (TOP..TOP + 48.0).contains(&drawing.rect.y0));
    let mut heights: Vec<f32> = strokes.map(|drawing| drawing.rect.y0.round()).collect();
    heights.sort_by(f32::total_cmp);
    assert_eq!(heights, [0.0, 16.0, 32.0].map(|y| (TOP + y + 11.5_f32).round()));
    assert_eq!(pixels(&case.output, &case.references), pixels(&case.source, &case.references));

    let (new, old) = (&records[2], &case.records[2]);
    assert_eq!((&new["dst_boxes"][0], &new["dst_text"]), (&old["src_box"], &old["src_text"]));
    assert_eq!(new["dst_raw"], old["dst_raw"], "the memory and the edit box work with the translation of the model");
}

/// Where a page is dark in an area.
fn pixels(path: &Path, area: &Rect) -> Vec<bool> {
    use mupdf::{Colorspace, Matrix};
    let page = open(path).load_page(0).unwrap();
    let picture = page.to_pixmap(&Matrix::IDENTITY, &Colorspace::device_gray(), false, true).unwrap();
    let (width, samples) = (picture.width() as usize, picture.samples());
    let rows = area.y0 as usize..area.y1 as usize;
    rows.flat_map(|y| (area.x0 as usize..area.x1 as usize).map(move |x| samples[y * width + x] < 128)).collect()
}

#[test]
fn restored_references_bring_no_hidden_text_of_the_source() {
    let mut case = Case::new();
    let split = case.records[2]["src_box"][1].as_f64().unwrap() + 16.0 / 792.0;
    let mut first = case.records[2].clone();
    (first["id"], first["source_key"]) = (json!("p1-04-x"), json!("k4"));
    first["src_box"][3] = json!(split); // the first entry as a paragraph of its own
    case.records[2]["src_box"][1] = json!(split);
    case.records.insert(2, first);
    assert_eq!(case.run().1.references, [1, 1]);
    let text = whole_text(&case.output);
    assert!(!text.contains("fraction of data") && !text.contains(HEADING), "{text}");
    assert!(REFERENCES.iter().all(|(_, url)| text.matches(url).count() == 1), "{text}");
}

#[test]
fn links_to_a_repaired_page_survive() {
    let case = Case::new();
    for path in [&case.source, &case.output] {
        change(path, |document| {
            document.new_page(PAGE).unwrap();
            let action = LinkAction::Dest(PdfDestination::Page { page: 0, kind: DestinationKind::Fit });
            let link = PdfLink { bounds: Rect::new(72.0, 72.0, 120.0, 84.0), action };
            let mut page = document.load_pdf_page(1).unwrap();
            assert_eq!(add_links(document, &mut page, &[link]), 0);
        });
    }
    assert_eq!(case.run().1.references, [1]);
    let document = open(&case.output);
    let found = links(&document.load_pdf_page(1).unwrap()).unwrap();
    assert!(matches!(found[..], [PdfLink { action: LinkAction::Dest(PdfDestination::Page { page: 0, .. }), .. }]), "{found:?}");
}

#[test]
fn a_reference_edited_by_hand_keeps_its_translation() {
    let case = Case::new();
    let area = Rect::new(60.0, TOP - 4.0, 560.0, TOP + 34.0);
    let before = joined(&case.spans(area));
    let (records, report) = case.run_with(&["k3"]);
    assert!(report.references.is_empty() && records[2] == case.records[2]);
    assert_eq!(joined(&case.spans(area)), before);
}

#[test]
fn a_change_that_would_hit_a_neighbour_is_not_made() {
    let case = Case::new();
    change(&case.output, |document| draw(document, &[(300.0, TOP + 44.0, 10.0, "neighbour")])); // where the source list ends
    let (records, report) = case.run();
    assert!(report.references.is_empty());
    assert_eq!(report.skipped, [1]);
    assert_eq!(report.headings, [1], "the rest of the page is repaired");
    assert_eq!(records[2], case.records[2]);
    assert!(whole_text(&case.output).contains("neighbour"));
}

#[test]
fn a_failure_or_a_cancellation_leaves_the_translation_alone() {
    let case = Case::new();
    let before = std::fs::read(&case.output).unwrap();
    let mut records = case.records.clone();
    let (edited, cancel) = (HashSet::new(), CancellationToken::new());
    let options = Options { edited: &edited, others: &[], known: &FIRST, cancel: &cancel, progress: &|_, _| cancel.cancel() };
    assert!(retouch(&case.folder.path().join("no.pdf"), &case.output, &mut records, &options).is_err());
    cancel.cancel();
    assert!(retouch(&case.source, &case.output, &mut records, &options).is_err());
    assert_eq!((std::fs::read(&case.output).unwrap(), records), (before, case.records));
    assert_eq!(std::fs::read_dir(case.folder.path()).unwrap().count(), 2, "nothing is left behind");
}

#[test]
fn a_translation_with_other_pages_is_left_alone() {
    let case = Case::new();
    change(&case.output, |document| drop(document.new_page(PAGE).unwrap()));
    let (before, mut records) = (std::fs::read(&case.output).unwrap(), case.records.clone());
    let options = Options { edited: &HashSet::new(), others: &[], known: &FIRST, cancel: &CancellationToken::new(), progress: &|_, _| {} };
    assert_eq!(retouch(&case.source, &case.output, &mut records, &options).unwrap(), None);
    assert_eq!(std::fs::read(&case.output).unwrap(), before);
}

#[test]
fn the_pages_are_counted() {
    let case = Case::new();
    let seen = RefCell::new(Vec::new());
    let options =
        Options { edited: &HashSet::new(), others: &[], known: &FIRST, cancel: &CancellationToken::new(), progress: &|done, total| seen.borrow_mut().push((done, total)) };
    retouch(&case.source, &case.output, &mut case.records.clone(), &options).unwrap();
    assert_eq!(seen.into_inner(), [(0, 1)]);
}

const ITEMS: [(&str, &str); 3] =
    [("Research", "Nghiên cứu"), ("Personas", "Chân dung"), ("Journeys", "Hành trình dài của người dùng")];

/// A list whose last item BabelDOC drew at `small` points instead of 11.
fn list(has_leaders: bool, small: f32) -> Case {
    let (mut source, mut output) = (Writer::new(1, PAGE), Writer::new(1, PAGE));
    let (faces, mut records) = (Faces::load().unwrap(), Vec::new());
    for (i, (english, vietnamese)) in ITEMS.iter().enumerate() {
        let y = 100.0 + i as f32 * 20.0;
        let tail = if has_leaders { format!(" {} {}", ".".repeat(70), i + 7) } else { String::new() };
        source.text(60.0, y, &(i + 1).to_string(), "tiro", 11.0);
        let end = source.text(80.0, y, &format!("{english}{tail}"), "tiro", 11.0);
        let (size, text) = (if i == 2 { small } else { 11.0 }, format!("{} {vietnamese}", i + 1));
        draw(&mut output.document, &[(60.0, y, size, &text)]);
        let drawn = Rect::new(59.0, y - 10.0, 61.0 + faces.width(SERIF, &text, size), y + 3.0);
        records.push(json!({
            "id": format!("p{i}"), "page": 1, "kind": "body", "layout_label": "plain text", "source_key": format!("k{i}"),
            "src_box": place(&source.document, &Rect::new(59.0, y - 10.0, end + 1.0, y + 3.0)),
            "dst_boxes": [place(&output.document, &drawn)],
            "src_text": format!("{} {english}{tail}", i + 1), "dst_text": text,
        }));
    }
    let folder = tempfile::tempdir().unwrap();
    let (source_path, output_path) = (folder.path().join("src.pdf"), folder.path().join("out.pdf"));
    save(&source.document, &source_path);
    save(&output.document, &output_path);
    Case { folder, source: source_path, output: output_path, records, references: Rect::new(0.0, 0.0, 0.0, 0.0) }
}

const WHOLE: Rect = Rect { x0: 0.0, y0: 0.0, x1: 612.0, y1: 792.0 };

#[test]
fn a_list_with_a_small_item_is_drawn_again_in_one_size() {
    let case = list(false, 6.0);
    let (records, report) = case.run();
    assert_eq!(report.lists, [1, 1, 1]);
    let spans = case.spans(WHOLE);
    assert!(spans.iter().all(|span| (span.size - 11.0).abs() < 0.01), "{spans:?}");
    let texts: Vec<&Span> = spans.iter().filter(|span| span.text.trim().len() > 2).collect();
    assert_eq!(texts.iter().map(|span| span.text.trim()).collect::<Vec<_>>(), ITEMS.map(|(_, vietnamese)| vietnamese));
    assert!(texts.iter().all(|span| (span.origin.x - 80.0).abs() < 0.1), "in the column of the source");
    assert_ne!(records[2]["dst_boxes"], case.records[2]["dst_boxes"]);
}

#[test]
fn lines_of_a_contents_list_keep_their_dots_and_numbers() {
    let case = list(true, 6.0);
    let ends = |path: &Path| {
        let words = PageText::read(&open(path).load_page(0).unwrap()).unwrap().words();
        let numbers = words.iter().filter(|word| ["7", "8", "9"].contains(&&word.text[..]) && word.bounds.x0 > 90.0);
        let mut ends: Vec<f32> = numbers.map(|word| word.bounds.x1.round()).collect();
        ends.sort_by(f32::total_cmp);
        ends
    };
    let expected = ends(&case.source);
    case.run();
    assert_eq!((ends(&case.output), expected.len()), (expected, 3));
    let words = PageText::read(&open(&case.output).load_page(0).unwrap()).unwrap().words();
    assert!(words.iter().filter(|word| word.text.starts_with("...")).count() >= 2);
}

#[test]
fn an_even_list_is_left_alone() {
    let case = list(false, 11.0);
    let before = std::fs::read(&case.output).unwrap();
    let (_, report) = case.run();
    assert_eq!((report, std::fs::read(&case.output).unwrap()), (Report::default(), before));
}
