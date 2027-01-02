//! Contents pages: finding them, translating their titles, and drawing them again.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use mupdf::pdf::PdfDocument;
use mupdf::shape::{FinishOptions, PdfColor};
use mupdf::{Point, Rect, Size};
use serde_json::{Value, json};

use super::models::error;
use super::support::{Writer, reopened, text_of};
use crate::contents_pages::cells::{Cell, Style};
use crate::contents_pages::entries::Entry;
use crate::contents_pages::redraw::{plan_entry, redraw, redraw_scan};
use crate::contents_pages::scan::Scan;
use crate::contents_pages::translate::{Translations, split_number, translate, translate_parts};
use crate::contents_pages::{ContentsPage, Part, find};
use crate::drawing::page_swap::copy_pages;
use crate::drawing::page_text::Word;
use crate::drawing::{Canvas, Face, Faces, PageText};
use crate::glossary::sha256_hex;
use crate::json::line;
use crate::pdf_store;
use crate::picture::Picture;
use crate::picture::page::{draw_at, to_image};
use crate::resume::Resume;
use crate::review::requests::sources_of_batch;
use crate::translator::{Model, Setup, Translator};

const CHAPTERS: [(&str, &str, &str); 11] = [
    ("1", "Introduction", "1"),
    ("1.1", "A History", "2"),
    ("1.2", "Optimization Process", "4"),
    ("1.3", "Mathematical Formulation", "5"),
    ("1.4", "Applications", "7"),
    ("1.5", "Minima", "10"),
    ("1.6", "Optimality Conditions", "10"),
    ("1.7", "Overview", "14"),
    ("2", "Derivatives and Gradients", "23"),
    ("2.1", "Derivatives", "23"),
    ("2.2", "Derivatives in Multiple Dimensions", "25"),
];
const VIETNAMESE: [(&str, &str); 14] = [
    ("Introduction", "Giới thiệu"),
    ("A History", "Lịch sử hình thành và phát triển"),
    ("Optimization Process", "Quy trình tối ưu hóa"),
    ("Mathematical Formulation", "Biểu diễn toán học của bài toán"),
    ("Applications", "Các ứng dụng thực tế"),
    ("Minima", "Các điểm cực tiểu"),
    ("Optimality Conditions", "Các điều kiện tối ưu"),
    ("Overview", "Tổng quan chung"),
    ("Derivatives and Gradients", "Đạo hàm và Gradient"),
    ("Derivatives", "Đạo hàm"),
    ("Derivatives in Multiple Dimensions", "Đạo hàm trong không gian nhiều chiều"),
    ("Contents", "Mục lục"),
    (LONG, "Mục có tên rất dài, không thể nằm gọn trên một dòng của trang mục lục, nên phải xuống dòng"),
    ("contents", "nội dung"),
];
const LONG: &str = "Wrapped: a very long entry title that does not fit on a single line of the contents page";

/// Leaders whose dashes are too short to see: their dots would be without end.
#[test]
fn dashes_too_short_to_see_are_no_leader() {
    let page = parsed(&contents(Kind::EndlessDashes)).unwrap();
    assert!(page.entries.iter().all(|entry| entry.leader.is_none()));
}

/// The boxes of an OCR are not exact: a column of page numbers still ends at the same place.
#[test]
fn page_numbers_of_a_scan_are_aligned_when_their_boxes_nearly_are() {
    let is_aligned = |kind, is_scan| {
        let page = find(&reopened(&contents(kind)), [0], |_| is_scan).unwrap().pop().unwrap();
        page.entries.iter().all(|entry| entry.is_aligned)
    };
    assert!(is_aligned(Kind::Uneven, true));
    assert!(!is_aligned(Kind::Uneven, false) && !is_aligned(Kind::Ragged, true));
}

/// The number of a scan moves as ink: it needs the room of its ink, also where the digits of the fonts are wider.
#[test]
fn a_page_number_of_a_scan_needs_the_room_of_its_ink() {
    let (page, faces) = (find(&reopened(&contents(Kind::Uneven)), [0], |_| true).unwrap().pop().unwrap(), Faces::load().unwrap());
    let mut entry = page.entries[2].clone();
    (entry.limit, entry.page.size) = (entry.page.bounds.x1, 2.0 * entry.page.size);
    let has_room = |is_scan| plan_entry(&entry, "Ngắn", &page, &faces, is_scan).is_some();
    assert!(has_room(true) && !has_room(false));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// Page numbers right after the titles.
    Ragged,
    Aligned,
    /// Aligned, with the page numbers a little beside their places, as an OCR finds them.
    Uneven,
    /// One title takes two lines.
    Wrapped,
    /// The chapter number is in the same piece of text as the title.
    Merged,
    /// The last entry is at the bottom of the page.
    Bottom,
    Dots,
    /// Dots in the same piece of text as the title.
    DotsInTitle,
    DrawnDots,
    DashedLine,
    EndlessDashes,
}

impl Kind {
    fn has_leader(self) -> bool {
        matches!(self, Self::Dots | Self::DotsInTitle | Self::DrawnDots | Self::DashedLine | Self::EndlessDashes)
    }
}

fn contents(kind: Kind) -> PdfDocument {
    let mut page = Writer::new(1, Size::new(576.0, 648.0));
    page.text(60.0, 100.0, "Contents", "tiit", 20.0);
    page.text(60.0, 40.0, "x", "tiro", 8.0);
    page.text(75.0, 40.0, "contents", "tiro", 8.0);
    let mut y = if kind == Kind::Bottom { 435.0 } else { 160.0 };
    let mut entries = CHAPTERS.to_vec();
    if kind == Kind::Wrapped {
        entries.insert(3, ("1.9", LONG, "6"));
    }
    for (number, title, folio) in entries {
        let is_section = number.contains('.');
        let size = if is_section { 9.0 } else { 10.0 };
        let (x, mut title_x) = if is_section { (80.0, 115.0) } else { (60.0, 78.0) };
        let font = if is_section { "tiro" } else { "tiit" };
        let is_merged = kind == Kind::Merged && !is_section;
        let mut width = page.width(title, font, size);
        if is_merged {
            title_x = x + page.width(number, "tiro", size) + 3.0;
            page.text(title_x, y, &format!("{number} {title}"), font, size);
        } else {
            page.text(x, y, number, "tiro", size);
            if title == LONG {
                page.text(title_x, y, "Wrapped: a very long entry title that does not", font, size);
                y += 11.0;
                width = page.text(title_x, y, "fit on a single line of the contents page", font, size) - title_x;
            } else if kind != Kind::DotsInTitle {
                page.text(title_x, y, title, font, size);
            }
        }
        let folio_width = page.width(folio, "tiro", size);
        if kind.has_leader() {
            let (start, stop) = (title_x + width + 6.0, 500.0 - folio_width - 6.0);
            let dots = ". ".repeat(((stop - start) / page.width(". ", "tiro", size)) as usize);
            match kind {
                Kind::DotsInTitle => drop(page.text(title_x, y, &format!("{title} {dots}"), font, size)),
                Kind::DrawnDots => page.shape(|shape| {
                    for k in 0..((stop - start - 1.0) / 3.2).ceil() as usize {
                        shape.draw_circle(Point::new(start + 1.0 + k as f32 * 3.2, y - 1.2), 0.7).unwrap();
                    }
                    shape.finish(&FinishOptions { fill: Some(PdfColor::gray(0.0)), color: None, ..Default::default() }).unwrap();
                }),
                Kind::DashedLine | Kind::EndlessDashes => page.shape(|shape| {
                    shape.draw_line(Point::new(start, y - 1.2), Point::new(stop, y - 1.2)).unwrap();
                    let line = FinishOptions {
                        color: Some(PdfColor::gray(0.0)),
                        width: 1.4,
                        dashes: Some(if kind == Kind::DashedLine { "[0.1 3.3] 0" } else { "[0.000001] 0" }.into()),
                        line_cap: Some(1),
                        ..Default::default()
                    };
                    shape.finish(&line).unwrap();
                }),
                _ => drop(page.text(start, y, &dots, "tiro", size)),
            }
        }
        let folio_x = if kind == Kind::Uneven {
            500.0 - folio_width - if is_section { 0.0 } else { 3.6 }
        } else if kind == Kind::Aligned || kind.has_leader() {
            500.0 - folio_width
        } else { title_x + width + 18.0 };
        page.text(folio_x, y, folio, "tiro", size);
        y += 15.0;
    }
    page.document
}

fn parsed(document: &PdfDocument) -> Option<ContentsPage> {
    find(&reopened(document), [0], |_| false).unwrap().pop()
}

/// A model that knows `names`, and keeps the lists it was sent.
fn model_of(names: &[(&str, &str)]) -> (Model, Arc<Mutex<Vec<Vec<String>>>>) {
    let names: HashMap<String, String> = names.iter().map(|(source, target)| ((*source).to_owned(), (*target).to_owned())).collect();
    let calls = Arc::<Mutex<Vec<Vec<String>>>>::default();
    let seen = calls.clone();
    let model = move |prompt: &str| {
        let sources = sources_of_batch(prompt);
        let sources: Vec<(String, String)> = sources.into_iter().map(|(id, text)| (id, text.as_str().unwrap().to_owned())).collect();
        seen.lock().unwrap().push(sources.iter().map(|(_, text)| text.clone()).collect());
        let answer: Value = sources.iter().map(|(id, text)| json!({"id": id, "output": names.get(text).unwrap_or(text)})).collect();
        Ok(line(&answer))
    };
    (Arc::new(model), calls)
}

fn translated(page: &ContentsPage, names: &[(&str, &str)]) -> Translations {
    let translator = Translator::new(Setup::new(model_of(names).0, None));
    translate(std::slice::from_ref(page), &translator, Path::new("none.csv"), "SYSTEM", 1).unwrap().pop().unwrap().unwrap()
}

/// The page drawn again, and the parts that stayed.
fn redrawn(document: &PdfDocument, page: &ContentsPage, names: &Translations) -> (PdfDocument, Vec<Part>) {
    let mut copy = copy_pages(document, [0]).unwrap();
    let left = redraw(&mut copy, 0, page, names, &Faces::load().unwrap()).unwrap();
    (reopened(&copy), left)
}

fn words(document: &PdfDocument) -> Vec<Word> {
    PageText::read(&document.load_page(0).unwrap()).unwrap().words()
}

fn assert_apart(words: &[Word]) {
    for (i, a) in words.iter().enumerate() {
        for b in &words[i + 1..] {
            let is_apart = (a.bounds.y0 - b.bounds.y0).abs() >= 3.0
                || a.bounds.x0 >= b.bounds.x1 - 0.5
                || b.bounds.x0 >= a.bounds.x1 - 0.5;
            assert!(is_apart, "{a:?} lies over {b:?}");
        }
    }
}

fn check(kind: Kind) {
    let source = contents(kind);
    let page = parsed(&source).unwrap_or_else(|| panic!("{kind:?}: a contents page"));
    assert_eq!(page.entries.len(), CHAPTERS.len() + usize::from(kind == Kind::Wrapped), "{kind:?}");
    let mut headings: Vec<&str> = page.headings.iter().map(|heading| heading.line.text.trim()).collect();
    headings.sort_unstable();
    assert_eq!(headings, ["Contents", "contents"], "{kind:?}");
    let is_aligned = kind == Kind::Aligned || kind.has_leader();
    assert!(page.entries.iter().all(|entry| entry.is_aligned == is_aligned), "{kind:?}");
    if kind.has_leader() {
        assert!(page.entries.iter().all(|entry| entry.leader.is_some() && !entry.title().contains('.')), "{kind:?}");
    }
    assert_eq!(page.entries.iter().any(|entry| entry.lines.len() == 2), kind == Kind::Wrapped);

    let names = translated(&page, &VIETNAMESE);
    assert_eq!(names[&Part::Heading(0)], "Mục lục");
    if kind == Kind::Merged {
        assert_eq!(names[&Part::Entry(0)], "1 Giới thiệu", "the number comes back after the translation");
    }
    let (drawn, left) = redrawn(&source, &page, &names);
    assert_eq!(left, [], "{kind:?}");
    let words = words(&drawn);
    assert_apart(&words);
    assert!(words.iter().all(|word| word.bounds.x0 >= 0.0 && word.bounds.x1 <= 576.0));
    let text = text_of(&drawn, 0).join("\n");
    assert!(text.contains("Giới thiệu") && !text.contains("Introduction"), "{text}");
    for entry in &page.entries {
        if let Some(number) = &entry.number {
            let stays = |word: &&Word| (word.bounds.x0 - number.bounds.x0).abs() < 0.6 && (word.bounds.y1 - number.bounds.y1).abs() < 3.0;
            assert!(words.iter().filter(stays).any(|word| word.text == number.text.trim()), "{kind:?}: {}", number.text);
        }
        let folio = entry.page.text.trim();
        let (top, bottom) = (entry.lines[0].bounds.y0 - 4.0, entry.last_line().bounds.y1 + 14.0);
        let beside = |word: &&Word| word.text == folio && word.bounds.y0 - 3.0 < bottom && word.bounds.y1 > top;
        let found: Vec<&Word> = words.iter().filter(beside).collect();
        assert!(!found.is_empty(), "{kind:?}: {folio}");
        if is_aligned {
            assert!(found.iter().any(|word| (word.bounds.x1 - 500.0).abs() <= 1.0), "{kind:?}: {found:?}");
        }
    }
    if kind.has_leader() {
        let drawings = drawn.load_pdf_page(0).unwrap().drawings().unwrap();
        assert!(!text.contains(". ."), "the old dots are gone");
        assert_eq!(drawings.len(), page.entries.len(), "one row of dots for each entry");
        assert!(drawings.iter().all(|row| row.dashes.as_ref().is_none_or(|dashes| dashes.dashes.is_empty())));
        for (entry, dots) in page.entries.iter().zip(&drawings) {
            let on_row = |word: &&Word| (word.bounds.y1 - entry.page.bounds.y1).abs() < 3.0;
            let title = words.iter().filter(on_row).filter(|word| word.bounds.x1 < 480.0).map(|word| word.bounds.x1).fold(0.0, f32::max);
            assert!(title < dots.rect.x0 + 0.5 && dots.rect.x1 < entry.page.bounds.x0 + 0.5, "{kind:?}: {} {:?}", entry.title(), dots.rect);
        }
    }
}

type Titles = BTreeMap<Part, String>;

#[test]
fn every_kind_of_contents_page_is_drawn_again() {
    use Kind::*;
    [Ragged, Aligned, Wrapped, Merged, Bottom, Dots, DotsInTitle, DrawnDots, DashedLine].into_iter().for_each(check);
}

/// The page as a picture on yellowish paper.
fn photographed(document: &PdfDocument) -> PdfDocument {
    let mut image = draw_at(&reopened(document).load_page(0).unwrap(), 300.0).unwrap();
    image.data.as_chunks_mut::<3>().0.iter_mut().for_each(|pixel| pixel[0] = (f32::from(pixel[0]) * 0.9) as u8);
    let (mut scan, faces, size) = (pdf_store::new(), Faces::load().unwrap(), Size::new(576.0, 648.0));
    scan.new_page(size).unwrap();
    let mut page = scan.load_pdf_page(0).unwrap();
    let mut canvas = Canvas::new(&mut scan, &mut page, &faces).unwrap();
    canvas.image(&to_image(&image).unwrap(), &Rect::new(0.0, 0.0, size.width, size.height)).unwrap();
    canvas.commit().unwrap();
    scan
}

/// The layer of an OCR knows neither the size nor the style of the letters.
fn without_style(mut page: ContentsPage) -> ContentsPage {
    for entry in &mut page.entries {
        for cell in entry.lines.iter_mut().chain([&mut entry.page]) {
            (cell.size, cell.style.is_italic, cell.style.color) = (6.0, false, [1.0, 0.0, 0.0]);
        }
    }
    page
}

#[test]
fn the_ink_of_a_scan_tells_how_its_text_looks() {
    let source = contents(Kind::Ragged);
    let mut page = without_style(parsed(&source).unwrap());
    Scan::read(&photographed(&source).load_pdf_page(0).unwrap()).unwrap().measure(&mut page, &Faces::load().unwrap());
    let mut sizes = Vec::new();
    for entry in &page.entries {
        let is_section = entry.number.as_ref().unwrap().text.contains('.');
        let (line, size) = (&entry.lines[0], if is_section { 9.0 } else { 10.0 });
        assert_eq!(line.style.is_italic, !is_section, "{}", line.text);
        assert!((0.75..1.1).contains(&(line.size / size)), "{}: {}", line.text, line.size); // the letters of Noto are wider than those of Times
        assert!(line.style.color.iter().all(|part| *part < 0.2) && entry.page.size == line.size, "{line:?}");
        sizes.extend(is_section.then_some(line.size));
    }
    assert!(sizes.iter().all(|size| *size == sizes[0]), "titles of one level are alike");
}

/// The fonts here have no Japanese letters, so these cannot be measured with them. Each fills a square as wide as the text is high.
#[test]
fn japanese_ink_has_the_size_of_its_squares() {
    const TITLE: &str = "テキスト生成の利用";
    let size = 9.0;
    let mut page = without_style(parsed(&contents(Kind::Ragged)).unwrap());
    let mut source = Writer::new(1, Size::new(576.0, 648.0));
    for entry in &mut page.entries {
        let line = &mut entry.lines[0];
        (line.text, line.bounds.x1) = (TITLE.into(), line.bounds.x0 + TITLE.chars().count() as f32 * size);
        source.shape(|shape| {
            for n in 0..TITLE.chars().count() {
                let left = line.bounds.x0 + n as f32 * size;
                shape.draw_rect(&Rect::new(left + 0.2, line.base - 0.8 * size, left + size - 0.2, line.base)).unwrap();
            }
            shape.finish(&FinishOptions { fill: Some(PdfColor::gray(0.0)), color: None, ..Default::default() }).unwrap();
        });
    }
    Scan::read(&photographed(&source.document).load_pdf_page(0).unwrap()).unwrap().measure(&mut page, &Faces::load().unwrap());
    let sizes: Vec<f32> = page.entries.iter().map(|entry| entry.lines[0].size).collect();
    assert!(sizes.iter().all(|found| (0.9..1.1).contains(&(found / size))), "{sizes:?}");
}

#[test]
fn a_scanned_contents_page_is_painted_over_and_written_again() {
    let source = contents(Kind::Ragged);
    let (mut scan, page) = (photographed(&source), parsed(&source).unwrap());
    let names = translated(&page, &CHAPTERS.map(|(_, title, _)| (title, "Ngắn")));
    let left = redraw_scan(&mut scan, 0, &mut without_style(page.clone()), &names, &Faces::load().unwrap()).unwrap();
    assert_eq!(left, []);
    let lines = text_of(&scan, 0);
    assert_eq!(lines.iter().filter(|line| *line == "Ngắn").count(), CHAPTERS.len(), "{lines:?}");
    assert!(!lines.iter().any(|line| line.chars().any(|c| c.is_ascii_digit())), "numbers stay ink, which nobody misreads");

    let after = draw_at(&reopened(&scan).load_page(0).unwrap(), 300.0).unwrap();
    let scale = 300.0 / 72.0;
    let ink = |image: &Picture, x0: f32, x1: f32, base: f32| {
        let [x0, y0, x1, y1] = [x0, base - 7.0, x1, base + 1.0].map(|v| (v * scale) as usize);
        image.crop(x0, y0, x1, y1).data.as_chunks::<3>().0.iter().filter(|pixel| pixel[1] < 140).count()
    };
    for entry in &page.entries {
        let (line, old) = (&entry.lines[0], &entry.page);
        let width = old.bounds.x1 - old.bounds.x0;
        let end = line.bounds.x0 + Faces::load().unwrap().width(line.style.face, "Ngắn", line.size);
        if end + 40.0 < old.bounds.x0 {
            assert_eq!(ink(&after, end + 30.0, old.bounds.x1 + 2.0, line.base), 0, "the old text of {} is gone", line.text);
        }
        assert!(ink(&after, end, end + 26.0 + width, line.base) > 20, "its page number moved along: {}", line.text);
    }
    let paper = |x: f32, y: f32| after.pixel((x * scale) as usize, (y * scale) as usize);
    let (clean, painted) = (paper(300.0, 600.0), paper(200.0, 190.0 - 3.0));
    assert!(clean.iter().zip(painted).all(|(a, b)| a.abs_diff(b) < 4), "{clean:?} {painted:?}");
}

#[test]
fn a_title_without_room_stays_in_english() {
    let source = contents(Kind::Aligned);
    let page = parsed(&source).unwrap();
    let mut names = translated(&page, &VIETNAMESE);
    let part = page.parts().iter().find(|(_, title)| title == "Applications").unwrap().0;
    names.insert(part, format!("Các ứng dụng {}", "rất dài ".repeat(40)));
    let (drawn, left) = redrawn(&source, &page, &names);
    assert_eq!(left, [part]);
    let text = text_of(&drawn, 0).join("\n");
    assert!(text.contains("Applications") && text.contains("Giới thiệu"));
    assert_apart(&words(&drawn));
}

const NAMES: [(&str, &str); 8] = [
    ("Foundations", "Nền tảng"),
    ("Methods", "Phương pháp"),
    ("Gradients", "Gradient"),
    ("Descent", "Xuống dốc"),
    ("Momentum", "Động lượng"),
    ("Constraints", "Ràng buộc"),
    ("Duality", "Đối ngẫu"),
    ("Algorithms", "Thuật toán"),
];

type Row = (String, String, String);

fn rows(count: usize) -> Vec<Row> {
    (0..count).map(|i| ((i % 8 + 1).to_string(), NAMES[i % 8].0.to_owned(), (3 + 4 * i).to_string())).collect()
}

fn rows_of(rows: &[(&str, &str, &str)]) -> Vec<Row> {
    rows.iter().map(|(number, title, page)| ((*number).into(), (*title).into(), (*page).into())).collect()
}

/// Number, title, and the page number right after it; in two columns when `columns` is 2.
fn plain(rows: &[Row], heading: Option<&str>, columns: usize) -> Writer {
    let mut page = Writer::new(1, Size::new(576.0, 648.0));
    if let Some(heading) = heading {
        page.text(60.0, 100.0, heading, "tiit", 20.0);
    }
    let in_column = rows.len().div_ceil(columns);
    for (i, (number, title, folio)) in rows.iter().enumerate() {
        let (x, y) = (60.0 + 270.0 * (i / in_column) as f32, 160.0 + 15.0 * (i % in_column) as f32);
        page.text(x, y, number, "tiro", 10.0);
        let end = page.text(x + 25.0, y, title, "tiro", 10.0);
        page.text(end + 14.0, y, folio, "tiro", 10.0);
    }
    page
}

#[test]
fn a_title_with_a_sign_the_fonts_lack_stays_in_english() {
    let source = plain(&rows(8), Some("Contents"), 1).document;
    let page = parsed(&source).unwrap();
    let mut names = NAMES;
    names[1].1 = "Gradient ∇f và ∂f";
    let (drawn, left) = redrawn(&source, &page, &translated(&page, &names));
    let text = text_of(&drawn, 0).join("\n");
    assert!(left.len() == 1 && text.contains("Methods") && !text.contains('∇') && text.contains("Nền tảng"), "{text}");
}

#[test]
fn a_short_page_needs_a_title_or_a_neighbour() {
    let is_found = |rows: usize, heading| parsed(&plain(&rows_of(&[("1", "One", "3"), ("2", "Two", "9"), ("3", "Three", "12")])[..rows], heading, 1).document).is_some();
    assert!(is_found(3, Some("Contents")));
    assert!(!is_found(3, None));

    let mut book = plain(&rows(8), Some("Contents"), 1).document;
    let tail = plain(&rows_of(&[("1", "Tail one", "63"), ("2", "Tail two", "66"), ("3", "Tail three", "69")]), None, 1).document;
    book.insert_pdf(&tail, mupdf::pdf::InsertPdfOptions::default()).unwrap();
    let found = find(&reopened(&book), 0..2, |_| false).unwrap();
    assert_eq!(found.iter().map(|page| page.index).collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn two_columns_do_not_run_into_each_other() {
    let source = plain(&rows(16), Some("Contents"), 2).document;
    let page = parsed(&source).unwrap();
    assert_eq!(page.entries.len(), 16);
    let longer = NAMES.map(|(source, target)| (source, format!("{target} rất dài thêm nữa để thử cột")));
    let longer: Vec<(&str, &str)> = longer.iter().map(|(source, target)| (*source, &target[..])).collect();
    let (drawn, _) = redrawn(&source, &page, &translated(&page, &longer));
    let words = words(&drawn);
    assert!(words.iter().filter(|word| word.bounds.x0 < 320.0 && word.bounds.y0 > 150.0).all(|word| word.bounds.x1 <= 330.0));
    assert_apart(&words);
}

#[test]
fn a_running_head_at_the_right_keeps_its_right_edge() {
    let mut page = plain(&rows(8), Some("Contents"), 1);
    page.text(475.0, 46.0, "contents", "tiro", 10.0);
    page.text(532.0, 46.0, "ix", "tiro", 10.0);
    let parsed = parsed(&page.document).unwrap();
    let (drawn, _) = redrawn(&page.document, &parsed, &translated(&parsed, &[("contents", "mục lục của sách")]));
    let head: Vec<Word> = words(&drawn).into_iter().filter(|word| word.bounds.y0 < 60.0 && word.bounds.x0 > 300.0 && word.text != "ix").collect();
    assert!(!head.is_empty() && head.iter().all(|word| word.bounds.x1 <= 523.0 && word.bounds.x0 > 400.0), "{head:?}");
}

#[test]
fn page_numbers_have_to_grow() {
    let appendix = [
        ("A.1", "Proofs", "A-1"),
        ("A.2", "Tables", "A-3"),
        ("A.3", "Notes", "A-7"),
        ("B.1", "Data", "B-1"),
        ("B.2", "Code", "B-4"),
        ("B.3", "Misc", "B-9"),
    ];
    assert!(parsed(&plain(&rows_of(&appendix), Some("Contents"), 1).document).is_some());
    let table = [5, 12, 3, 9, 1, 20, 2, 18].iter().enumerate();
    let table: Vec<Row> = table.map(|(i, page)| ((i + 1).to_string(), format!("Part {}", i + 1), page.to_string())).collect();
    assert!(parsed(&plain(&table, Some("Contents"), 1).document).is_none());
}

#[test]
fn numbers_that_ocr_misread_do_not_hide_the_page() {
    let rows = [
        ("3.", "Bracketing", "43"),
        ("3-1", "Unimodality", "43"),
        ("3.2", "Finding Brackets", "44"),
        ("33", "Fibonacci Search", "45"),
        ("3-4", "Golden Section", "47"),
        ("4a", "Descent Directions", "61"),
        ("4.2", "Step Factors", "62"),
        ("43", "Line Search", "64"),
        ("4.4", "Approximate Search", "65"),
        ("4.5", "Trust Regions", "71"),
    ];
    assert!(parsed(&plain(&rows_of(&rows), Some("Contents"), 1).document).is_some());
}

#[test]
fn prose_and_tables_are_no_contents() {
    let mut prose = Writer::new(1, Size::new(576.0, 648.0));
    for line in 0..30 {
        prose.text(60.0, 90.0 + 14.0 * line as f32, &"Gradient descent updates the parameters step by step. ".repeat(2), "tiro", 10.0);
    }
    assert!(parsed(&prose.document).is_none());
    let mut table = Writer::new(1, Size::new(576.0, 648.0));
    for (i, value) in ["93", "12", "57", "8", "71", "40", "3"].into_iter().enumerate() {
        table.text(60.0, 100.0 + 15.0 * i as f32, &format!("{} method", NAMES[i].0), "tiro", 10.0);
        table.text(200.0, 100.0 + 15.0 * i as f32, value, "tiro", 10.0);
    }
    assert!(parsed(&table.document).is_none());
}

fn cell(text: &str) -> Cell {
    let style = Style { face: Face { is_serif: true, is_bold: false }, is_italic: false, color: [0.0; 3] };
    Cell::new(text, Rect::new(0.0, 0.0, 1.0, 1.0), 1.0, 10.0, style)
}

#[test]
fn the_lines_of_a_title_are_joined() {
    let title = |lines: &[&str]| {
        let lines = lines.iter().map(|line| cell(line)).collect();
        Entry { number: None, lines, page: cell("5"), leader: None, limit: 0.0, is_aligned: false }.title()
    };
    assert_eq!(title(&["A state-of-the-", "art survey"]), "A state-of-the-art survey");
    assert_eq!(title(&["Gradient", "descent methods"]), "Gradient descent methods");
    assert_eq!(title(&["テキスト生成", "AIを用いる"]), "テキスト生成AIを用いる");
}

#[test]
fn the_longest_piece_of_a_title_gives_its_style() {
    let mut page = Writer::new(1, Size::new(576.0, 648.0));
    for i in 0..7 {
        let y = 160.0 + 15.0 * i as f32;
        page.text(60.0, y, &(i + 1).to_string(), "tiro", 10.0);
        let end = page.text(85.0, y, "The ", "tiit", 10.0);
        let end = page.text(end, y, "norm", "tiit", 10.0);
        let end = page.text(end, y, "s", "tiro", 10.0);
        page.text(end + 20.0, y, &(3 + 4 * i).to_string(), "tiro", 10.0);
    }
    let parsed = parsed(&page.document).unwrap();
    assert!(parsed.entries.iter().all(|entry| entry.lines[0].style.is_italic && entry.title() == "The norms"));
}

/// Contents as in the BABOK guide: the page number 0.83 em after the title, closer than the parts of a title may be, and "®" raised (written
/// as ^); the first row at `top`, headings of chapters before the rows `chapters`.
fn tight(rows: &[Row], top: f32, heading: Option<&str>, chapters: &[usize], running: Option<&str>) -> Writer {
    let mut page = Writer::new(1, Size::new(576.0, 648.0));
    if let Some(running) = running {
        page.text(60.0, 30.0, running, "tiro", 8.0);
    }
    if let Some(heading) = heading {
        page.text(60.0, top - 30.0, heading, "tiit", 20.0);
    }
    let mut y = top;
    for (i, (number, title, folio)) in rows.iter().enumerate() {
        if chapters.contains(&i) {
            page.text(60.0, y, &format!("Chapter {}: Part {}", i + 1, i + 1), "tibo", 12.0);
            y += 17.5;
        }
        page.text(100.0, y, number, "tiro", 10.0);
        let mut x = 140.0;
        for (k, part) in title.split('^').enumerate() {
            if k > 0 {
                x = page.text(x, y - 3.0, "®", "tiro", 7.0);
            }
            x = page.text(x, y, part, "tiro", 10.0);
        }
        page.text(x + 8.3, y, folio, "tiro", 10.0);
        y += 17.5;
    }
    page
}

#[test]
fn tight_rows_are_read() {
    let rows: Vec<Row> = (1..9).map(|i| (format!("1.{i}"), format!("Section number {i}"), (3 * i + 1).to_string())).collect();
    let entries = |page: Writer| parsed(&page.document).map_or(Vec::new(), |page| page.entries);
    let found = entries(tight(&rows, 160.0, None, &[], None));
    assert!(found.len() == 8 && found[0].page.text.trim() == "4", "the page number is no part of the title");

    let raised: Vec<Row> = rows.iter().map(|(number, title, page)| (number.clone(), format!("The BABOK^ Guide {}", &title[15..]), page.clone())).collect();
    let found = entries(tight(&raised, 160.0, None, &[], None));
    assert!(found.len() == 8 && found[0].title().starts_with("The BABOK®"), "{:?}", found.first().map(Entry::title));

    assert_eq!(entries(tight(&rows, 40.0, None, &[], Some("Table of Contents"))).len(), 8, "the first entry is at the top of the page");
    let mut stray = tight(&rows, 160.0, None, &[], None);
    for (x, text) in [(300.0, "2.3"), (330.0, "Running head"), (400.0, "17")] {
        stray.text(x, 40.0, text, "tiro", 8.0);
    }
    assert_eq!(entries(stray).len(), 8, "a running head with a number in another column is no entry");
    assert_eq!(entries(tight(&rows, 160.0, Some("Table of Contents"), &[0, 3, 5], None)).len(), 8);
    assert!(entries(tight(&rows[..7], 160.0, None, &[0, 2, 4, 6], None)).is_empty(), "many headings need a title on the page");
}

#[test]
fn a_page_shown_turned_is_read_and_drawn_as_it_is_shown() {
    // what stands upright on a page that is shown turned is written sideways in its contents
    let upright = contents(Kind::Ragged);
    let mut turned = copy_pages(&upright, [0]).unwrap();
    let mut page = turned.load_pdf_page(0).unwrap();
    page.insert_contents(&mut turned, b"q 0 1 -1 0 648 0 cm\n", false).unwrap();
    page.insert_contents(&mut turned, b"\nQ", true).unwrap();
    page.object().dict_put("MediaBox", turned.new_object_from_str("[0 0 648 576]").unwrap()).unwrap();
    page.set_rotation(90).unwrap();
    let turned = reopened(&turned);
    let page = parsed(&turned).unwrap();
    assert_eq!((page.width, page.height, page.entries.len()), (576.0, 648.0, 11));
    let (drawn, left) = redrawn(&turned, &page, &translated(&page, &VIETNAMESE));
    let (expected, _) = redrawn(&upright, &parsed(&upright).unwrap(), &translated(&page, &VIETNAMESE));
    assert!(left.is_empty());
    let places = |document: &PdfDocument| {
        let words = words(document).into_iter().map(|word| (word.text, word.bounds.x0.round() as i32, word.bounds.y0.round() as i32));
        words.collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(places(&drawn), places(&expected));
}

#[test]
fn a_number_in_front_of_a_title_is_no_part_of_it() {
    for (text, number, title) in [
        ("１.１ 目的とスコープ", "１.１", "目的とスコープ"),
        ("第3章 まとめ", "第3章", "まとめ"),
        ("2.1 Intro", "2.1", "Intro"),
        ("10  Intro", "10", "Intro"),
        ("A.1 Proofs", "A.1", "Proofs"),
        ("A History", "", "A History"),
    ] {
        assert_eq!(split_number(text), (number, title));
    }
}

/// The request is that of the Python core: an edit or a translation made there is found again, and the model is asked the same.
#[test]
fn the_request_is_that_of_the_python_core() {
    let folder = tempfile::tempdir().unwrap();
    let table = folder.path().join("g.csv");
    std::fs::write(&table, "source,target,tgt_lng\nrouter,bộ định tuyến,vi\nFoo,x,vi\nGradient descent,xuống dốc,vi\n").unwrap();
    let sent = Arc::<Mutex<String>>::default();
    let seen = sent.clone();
    let model: Model = Arc::new(move |prompt: &str| {
        *seen.lock().unwrap() = prompt.to_owned();
        Ok(r#"[{"id": 0, "output": "a"}, {"id": "1", "output": " b  c "}]"#.to_owned())
    });
    let parts = vec![(Part::Entry(0), "Gradient descent".to_owned()), (Part::Entry(1), "1.2 The router \"x\"".to_owned())];
    let found = translate_parts(&[parts], &Translator::new(Setup::new(model, None)), &table, " SYSTEM\n", 1).unwrap().pop().unwrap().unwrap();
    assert_eq!(sha256_hex(sent.lock().unwrap().as_bytes()), "170b38a317c68dce673463c263a2ce13822498c59ee989cbb5ba8b54a504b5bf");
    assert_eq!((&found[&Part::Entry(0)][..], &found[&Part::Entry(1)][..]), ("a", "1.2 b c"));
}

const PAGES: [&[&str]; 4] = [
    &["Contents", "1 Introduction", "1.1 Exercises"],
    &["2 Methods", "2.1 Exercises", "Summary"],
    &["3 Results", "3.1 Exercises"],
    &["4 Notes", "Summary"],
];

/// Translates [`PAGES`] with `workers`; the request with the title `broken` fails. Returns the translations, the requests, and how many ran at
/// once.
fn translate_pages(workers: usize, resume: bool, broken: &'static str) -> (Vec<Option<Titles>>, Vec<Vec<String>>, usize) {
    let (inner, calls) = model_of(&[]);
    let running = Arc::new((Mutex::new((0_usize, 0_usize)), Condvar::new()));
    let counted = running.clone();
    let model: Model = Arc::new(move |prompt: &str| {
        {
            let (running, changed) = &*counted;
            let mut running = running.lock().unwrap();
            running.0 += 1;
            running.1 = running.0.max(running.1);
            changed.notify_all();
            // the first request waits for a second one: on a busy machine that may take a while
            drop(changed.wait_timeout_while(running, Duration::from_secs(20), |running| workers > 1 && running.1 < 2).unwrap());
        }
        let answer = inner(prompt);
        counted.0.lock().unwrap().0 -= 1;
        if sources_of_batch(prompt).values().any(|source| source == broken) { Err(error("lỗi giả", "server")) } else { answer }
    });
    let home = tempfile::tempdir().unwrap();
    let resume = resume.then(|| Arc::new(Resume::new(home.path(), json!({}))));
    let translator = Translator::new(Setup { resume, ..Setup::new(model, None) });
    let pages = PAGES.map(|names| names.iter().enumerate().map(|(i, name)| (Part::Entry(i), (*name).to_owned())).collect::<Vec<_>>());
    let found = translate_parts(&pages, &translator, Path::new("none.csv"), "S", workers).unwrap();
    let mut calls = calls.lock().unwrap().clone();
    calls.sort();
    let at_once = running.0.lock().unwrap().1;
    (found.into_iter().map(|page| page.map(|page| page.into_iter().collect())).collect(), calls, at_once)
}

#[test]
fn pages_are_translated_at_the_same_time_and_a_repeated_title_once() {
    let count = |calls: &[Vec<String>], title: &str| calls.iter().flatten().filter(|sent| *sent == title).count();
    let (one_by_one, calls, _) = translate_pages(1, true, "");
    let (together, same_calls, at_once) = translate_pages(4, true, "");
    assert!(one_by_one.iter().all(Option::is_some), "{one_by_one:?}");
    assert!(at_once > 1);
    assert_eq!((&together, &same_calls), (&one_by_one, &calls));
    assert_eq!((count(&calls, "Exercises"), count(&calls, "Summary")), (1, 1));

    let (failed, calls, _) = translate_pages(4, true, "Contents");
    assert_eq!(failed.iter().map(Option::is_some).collect::<Vec<_>>(), [false, true, true, true], "the other pages are translated");
    assert_eq!(failed[1].as_ref().unwrap()[&Part::Entry(1)], "2.1 Exercises");
    assert!(calls.contains(&vec!["Exercises".to_owned()]), "sent by a later page, as the first one failed");

    let (_, calls, _) = translate_pages(4, false, "");
    assert_eq!(count(&calls, "Exercises"), 3, "nothing keeps the translation for the later pages");
}

#[test]
fn a_title_may_be_a_little_wider_than_the_source() {
    let source = contents(Kind::Aligned);
    let page = parsed(&source).unwrap();
    let faces = Faces::load().unwrap();
    for entry in &page.entries {
        let plan = plan_entry(entry, "Mục đích và phạm vi của tài liệu", &page, &faces, false).expect("there is room");
        assert!(plan.page.is_none() && plan.texts.iter().all(|text| text.size <= entry.lines[0].size));
    }
}
