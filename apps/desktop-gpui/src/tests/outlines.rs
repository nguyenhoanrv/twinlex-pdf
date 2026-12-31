//! Sets of pages, the table of contents and the chapters.

use serde_json::Value;

use super::pdf::{Files, Page};
use crate::reader::document::Document;
use crate::reader::outline::{Chapter, Entry, FRONT_MATTER, active, chapter_of, chapters, entry, flatten, from_text, from_titles};
use crate::reader::page_set::PageSet;
use crate::reader::paragraph_map::ParagraphMap;

const OPTIMIZATION: &str = include_str!("../../../desktop/src/pdf/fixtures/optimization-toc.json");
const TITLED: &str = include_str!("../../../desktop/src/pdf/fixtures/titled-paragraphs.json");

fn set(spec: &str, pages: usize) -> PageSet {
    PageSet::parse(spec, pages).unwrap()
}

#[test]
fn pages_read_like_the_core_writes_them() {
    for (spec, normal) in [
        ("5-8,1-3,2-4,7", Some("1-8")),
        ("9,3,1", Some("1,3,9")),
        (" 1 - 3 , 7 ", Some("1-3,7")),
        ("5-", Some("5-20")),
        ("-3,17-", Some("1-3,17-20")),
        ("0-3", Some("1-3")),
        ("18-99", Some("18-20")),
        ("30-40", Some("")),
        ("5-2", Some("")),
        ("1-99999999999999999999999", None),
        ("", None),
    ] {
        assert_eq!(set(spec, 20).to_spec(20).as_deref(), normal, "{spec}");
    }
    for wrong in ["1,,2", "a", "1-2-3", "-", "1;2", ",", "1,", "+1"] {
        assert!(PageSet::parse(wrong, 10).is_none(), "{wrong}");
    }
}

#[test]
fn sets_of_pages_add_and_subtract() {
    let a = set("1-10,20-30", 100);
    assert_eq!(a.union(&set("11-19", 100)), set("1-30", 100));
    assert_eq!(a.minus(&set("5-22", 100)), set("1-4,23-30", 100));
    assert_eq!(a.minus(&set("3-4,6-7", 100)), set("1-2,5,8-10,20-30", 100));
    assert!(a.minus(&a).is_empty());
    assert_eq!(a.intersect(&set("8-25", 100)), set("8-10,20-25", 100));
    assert!(a.has(9) && !a.has(10));
    assert_eq!(a.len(), 21);
    assert!(a.has_all(19..=29) && !a.has_all(5..=10));
}

fn read(entries: &Value) -> Vec<Entry> {
    entries
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let page = e["page"].as_u64().map(|page| page as usize - 1);
            entry(e["title"].as_str().unwrap(), page, e["midPage"] == true, read(&e["children"]))
        })
        .collect()
}

fn book() -> Vec<Chapter> {
    let file: Value = serde_json::from_str(OPTIMIZATION).unwrap();
    chapters(&read(&file["outline"]), file["numPages"].as_u64().unwrap() as usize)
}

/// Title, first and last page as printed.
fn pages(chapters: &[Chapter]) -> Vec<(&str, usize, usize)> {
    chapters.iter().map(|c| (c.title.as_str(), c.start + 1, c.end + 1)).collect()
}

#[test]
fn chapters_cover_a_whole_book() {
    let chapters = book();
    assert_eq!(pages(&chapters)[..2], [(FRONT_MATTER, 1, 14), ("Preface", 15, 18)]);
    let introduction = &chapters[3];
    assert_eq!(pages(std::slice::from_ref(introduction)), [("Introduction", 21, 42)]);
    assert_eq!((introduction.id.as_str(), introduction.children[4].id.as_str()), ("2", "2.4"));
    let find = |title: &str| pages(&introduction.children).into_iter().find(|(t, ..)| *t == title).unwrap();
    // Both start on page 30.
    assert_eq!((find("Minima"), find("Optimality Conditions")), (("Minima", 30, 30), ("Optimality Conditions", 30, 33)));
    assert_eq!(find("Exercises"), ("Exercises", 40, 42));
    assert!((0..634).all(|page| chapter_of(&chapters, page).is_some()));
    assert_eq!(chapters.last().unwrap().end, 633);
    // A page two sections share belongs to the later one.
    assert_eq!(chapter_of(&introduction.children, 29).unwrap().title, "Optimality Conditions");
    assert!(chapter_of(&chapters, 700).is_none());
}

#[test]
fn chapters_of_odd_tables_of_contents() {
    let e = |title: &str, page: Option<usize>, mid_page: bool, children: Vec<Entry>| entry(title, page.map(|p| p - 1), mid_page, children);
    let broken = [
        e("A", Some(1), false, vec![]),
        e("Hỏng", None, false, vec![e("Con", Some(20), false, vec![])]),
        e("Ngoài", Some(999), false, vec![]),
        e("B", Some(50), false, vec![]),
    ];
    assert_eq!(pages(&chapters(&broken, 100)), [("A", 1, 19), ("Con", 20, 49), ("B", 50, 100)]);
    let shared = [e("A", Some(1), false, vec![]), e("B", Some(10), true, vec![]), e("C", Some(20), false, vec![])];
    assert_eq!(pages(&chapters(&shared, 30)), [("A", 1, 10), ("B", 10, 19), ("C", 20, 30)]);
    assert_eq!(pages(&chapters(&[e("A", Some(5), true, vec![])], 30))[0], (FRONT_MATTER, 1, 5));
    assert!(chapters(&[], 10).is_empty() && chapters(&[e("X", None, false, vec![])], 10).is_empty());
}

fn titles(entries: &[Entry]) -> Vec<(usize, String, usize)> {
    flatten(entries).into_iter().map(|(depth, e)| (depth, e.title.clone(), e.page.unwrap() + 1)).collect()
}

#[test]
fn a_table_of_contents_from_the_headings_of_the_translation() {
    let map = ParagraphMap::parse(&serde_json::from_str(TITLED).unwrap()).unwrap();
    let entries = from_titles(&map, &PageSet::whole(6));
    let expected = [
        (0, "Chú ý là tất cả những gì bạn cần", 1),
        (0, "Tóm tắt", 1),
        (0, "1 Giới thiệu", 2),
        (0, "2 Bối cảnh", 2),
        (0, "3 Kiến trúc mô hình", 3),
        (1, "3.1 Chồng bộ mã hóa và giải mã", 3),
        (1, "3.2 Cơ chế chú ý", 4),
        (2, "3.2.1 Chú ý tích vô hướng có co giãn", 4),
        (0, "4 Vì sao tự chú ý", 5),
        (0, "Tài liệu tham khảo", 6),
    ];
    assert_eq!(titles(&entries), expected.map(|(depth, title, page)| (depth, title.to_owned(), page)));
    assert_eq!(entries[0].paragraph.as_deref(), Some("p1-01-aaaaaa"));
    assert_eq!(from_titles(&map, &set("1-2", 6)).len(), 4);
    let flat = flatten(&entries);
    assert_eq!(active(&flat, 3), Some(7));
    assert_eq!(active(&flat, 0), Some(1));
}

#[test]
fn headings_by_the_size_of_the_text() {
    // Helvetica is 12 pt here, so the headings come from `large`.
    let page = Page::new(&[(100, 700, "Body text long enough to be the size most characters have"), (100, 680, "and more of it")]);
    let files = Files::new();
    let document = Document::open(&files.pdf("plain.pdf", &[page])).unwrap();
    let mut lines = document.text_lines(0).unwrap();
    assert_eq!(lines.iter().map(|l| (l.size, l.text.trim())).collect::<Vec<_>>()[1], (12.0, "and more of it"));
    assert!(from_text(&lines).is_empty());
    let mut heading = |page: usize, size: f32, baseline: f32, text: &str| {
        lines.push(crate::reader::outline::TextLine { page, size, baseline, text: text.into() });
    };
    heading(1, 24.0, 90.0, "Chapter 1");
    heading(1, 24.0, 118.0, "Optimization ");
    heading(1, 12.0, 200.0, "body again");
    heading(2, 30.0, 90.0, "42");
    heading(2, 16.0, 200.0, "1.1 A History");
    assert_eq!(titles(&from_text(&lines)), [(0, "Chapter 1 Optimization".to_owned(), 2), (0, "1.1 A History".to_owned(), 3)]);
}

#[test]
fn the_table_of_contents_of_a_file() {
    let files = Files::new();
    let pages = vec![Page::new(&[]); 5];
    let document = Document::open(&files.pdf_with_outline("a.pdf", &pages, &[("One", 0, 0), ("Two", 3, 400)])).unwrap();
    let entries = document.outline().unwrap();
    assert_eq!(entries, [entry("One", Some(0), false, vec![]), entry("Two", Some(3), true, vec![])]);
    assert!(Document::open(&files.pdf("b.pdf", &pages)).unwrap().outline().unwrap().is_empty());
}
