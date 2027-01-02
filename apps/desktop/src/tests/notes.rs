//! Highlights and notes: where they stand, how they are kept, and what the panel does with them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use desktop_core::contracts::notes::Highlight;
use gpui_kit::TestAppContext;
use serde_json::{Value, json};

use super::Ui;
use super::data::{map_json, record};
use super::pdf::{Files, Page};
use super::reader::main_key;
use crate::notes::anchor::{Pages, Quote};
use crate::notes::sentences::{matching, sentences};
use crate::notes::text::{clean, find_all, offset};
use crate::notes::{HighlightColor, boxes_of, in_reading_order};
use crate::reader::Side;
use crate::reader::document::{Document, SelectedPart, TextSelection};
use crate::reader::paragraph_map::ParagraphMap;
use crate::reader::sidebar::Tab;
use crate::saver::Saver;

// ---------- Text ----------

fn found<'a>(text: &'a str, needle: &str) -> Vec<&'a str> {
    find_all(text, needle).into_iter().map(|range| &text[range]).collect()
}

#[test]
fn text_is_found_over_line_breaks_ligatures_and_loose_marks() {
    assert_eq!(found("Tiếng Việt là", "Tie\u{302}\u{301}ng Vie\u{323}\u{302}t"), ["Tiếng Việt"]);
    assert_eq!(found("Vie\u{323}\u{302}t là", "Việt"), ["Vie\u{323}\u{302}t"]);
    assert_eq!(found("the ﬁnal word", "final"), ["ﬁnal"]);
    assert_eq!(found("representa- tion model", "representa-tion"), ["representa- tion"]);
    assert_eq!(found("Trans former", "Transformer"), ["Trans former"]);
    assert_eq!(find_all("the cat and the dog and the bird", "the").iter().map(|r| r.start).collect::<Vec<_>>(), [0, 12, 24]);
    assert!(find_all("the cat", "   ").is_empty() && find_all("the cat", "zebra").is_empty());
}

#[test]
fn japanese_text_is_found_over_a_stray_space_and_in_wide_letters() {
    let page = "近年の大規模言語モデルの発展は目覚ましく、機械 翻訳を含む技\n術は大きな進展を遂げている。";
    assert_eq!(found(page, "機械翻訳"), ["機械 翻訳"]);
    assert_eq!(found(page, "含む技術は"), ["含む技\n術は"]);
    assert_eq!(found("第４章 まとめ", "第4章"), ["第４章"]);
}

#[test]
fn places_count_as_the_old_app_counts_them() {
    let text = "a 𝛼 việt";
    let at = |needle: &str| offset(text, find_all(text, needle)[0].start);
    assert_eq!((at("𝛼"), at("việt")), (2, 5));
    assert_eq!(clean("  a\n\n b\tc "), "a b c");
}

// ---------- Sentences ----------

const SOURCE: &str = "These effects can be modified in part through strong, positive, and trust-based relationships with stakeholders. Business analysts actively manage relationships with stakeholders who:";
const TRANSLATION: &str = "Có thể giảm nhẹ phần nào các tác động này nhờ những mối quan hệ vững chắc, tích cực và dựa trên lòng tin với stakeholder. BA chủ động quản lý quan hệ với những stakeholder:";

fn cut(text: &str) -> Vec<&str> {
    sentences(text).into_iter().map(|range| &text[range]).collect()
}

fn matched<'a>(own: &str, other: &'a str, picked: &str) -> Option<&'a str> {
    let at = own.find(picked).unwrap();
    matching(own, other, at..at + picked.len()).map(|range| &other[range])
}

#[test]
fn sentences_of_three_languages() {
    assert_eq!(cut(SOURCE).len(), 2);
    assert_eq!(cut(TRANSLATION)[1], "BA chủ động quản lý quan hệ với những stakeholder:");
    assert_eq!(cut("これは文です。次の文です。"), ["これは文です。", "次の文です。"]);
}

#[test]
fn abbreviations_and_numbers_do_not_end_a_sentence() {
    assert_eq!(
        cut("See Fig. 3 for details. Smith et al. [5] report 3.5 points."),
        ["See Fig. 3 for details.", "Smith et al. [5] report 3.5 points."]
    );
}

#[test]
fn the_matching_sentence_in_both_directions() {
    let business = "Business analysts actively manage relationships with stakeholders who:";
    assert_eq!(matched(TRANSLATION, SOURCE, "chủ động quản lý quan hệ với những stakeholder:"), Some(business));
    assert_eq!(matched(SOURCE, TRANSLATION, "strong, positive"), Some(cut(TRANSLATION)[0]));
    assert_eq!(matched("これは文です。次の文です。", "Đây là câu một. Đây là câu hai.", "次の"), Some("Đây là câu hai."));
}

#[test]
fn every_touched_sentence_but_not_one_touched_by_its_full_stop() {
    let (own, other) = ("One a. Two b. Three c.", "Một a. Hai b. Ba c.");
    assert_eq!(matched(own, other, "a. Two"), Some("Một a. Hai b."));
    assert_eq!(matched(own, other, ". Two"), Some("Hai b."));
}

#[test]
fn the_whole_paragraph_when_pairing_would_be_a_guess() {
    assert_eq!(matched(SOURCE, TRANSLATION, SOURCE), None);
    assert_eq!(matched("One. Two.", "Một và hai.", "One"), None);
    assert_eq!(matched("Only one", "Chỉ một", "one"), None);
    assert_eq!(matching("", "", 0..0), None);
    assert_eq!(matching("One. Two.", "Một. Hai.", 50..60), None);
}

// ---------- Places on a page ----------

const BOX: [f32; 4] = [0.1, 0.1, 0.9, 0.25];

fn paragraph(id: &str, page: usize, source: &str, translation: &str) -> String {
    record(id, page, BOX, &[BOX]).replace(&format!("source of {id}"), source).replace(&format!("bản dịch của {id}"), translation)
}

/// The original and the translation have the same lines, on one page.
fn pages(files: &Files, source: &[&'static str], translation: &[&'static str], records: &[String]) -> Pages {
    let page = |lines: &[&'static str]| Page::new(&lines.iter().enumerate().map(|(i, line)| (70, 700 - 20 * i as u32, *line)).collect::<Vec<_>>());
    let open = |name, lines| Some(Document::open(&files.pdf(name, &[page(lines)])).unwrap());
    let map = ParagraphMap::parse(&serde_json::from_str(&map_json(records)).unwrap()).unwrap();
    Pages { documents: [open("a.pdf", source), open("b.pdf", translation)], map: Arc::new(map) }
}

fn selected(pages: &Pages, side: Side, text: &str, nth: usize) -> TextSelection {
    let document = pages.documents[side.index()].as_ref().unwrap();
    let query = desktop_core::library_search::Query::new(text).unwrap();
    let boxes = document.find(0, &query).unwrap()[nth].boxes.clone();
    TextSelection { parts: vec![SelectedPart { page: 0, boxes, text: text.into() }] }
}

fn highlight(text: &str, offset: i64) -> Highlight {
    serde_json::from_value(json!({
        "id": "h1", "paragraph_id": "p", "side": "dst", "page": 1, "color": "blue", "rects": [[0.2, 0.1, 0.3, 0.125]], "text": text, "offset": offset,
        "created_at": "2026-11-21",
    }))
    .unwrap()
}

#[test]
fn a_selection_knows_its_paragraph_and_which_of_equal_words_it_is() {
    let files = Files::new();
    let text = "the cat sat on the mat";
    let pages = pages(&files, &["the cat sat on", "the mat"], &["x"], &[paragraph("p", 1, text, "x")]);
    let draft = |nth| pages.drafts(Side::Source, &selected(&pages, Side::Source, "the", nth), HighlightColor::Red, Some("note")).remove(0);
    assert_eq!((draft(0).paragraph.as_str(), draft(0).offset), ("p", 0));
    assert_eq!((draft(1).offset, draft(1).note.as_deref()), (15, Some("note")));
    // Text the map does not have is marked all the same.
    let other = TextSelection { parts: vec![SelectedPart { page: 0, boxes: vec![[0.1, 0.8, 0.2, 0.9]], text: "elsewhere".into() }] };
    let draft = pages.drafts(Side::Source, &other, HighlightColor::Red, None).remove(0);
    assert_eq!((draft.paragraph.as_str(), draft.offset), ("", -1));
}

#[test]
fn a_selection_over_two_pages_makes_two_highlights_with_one_note() {
    let part = |page, text: &str| SelectedPart { page, boxes: vec![[0.1, 0.1, 0.2, 0.2]], text: text.into() };
    let selection = TextSelection { parts: vec![part(0, "short"), part(1, " \n"), part(2, "the longer\npart")] };
    let drafts = Pages::default().drafts(Side::Source, &selection, HighlightColor::Yellow, Some("n"));
    let made: Vec<_> = drafts.iter().map(|d| (d.page, d.text.as_str(), d.note.is_some())).collect();
    assert_eq!(made, [(0, "short", false), (2, "the longer part", true)]);
}

#[test]
fn words_light_only_their_sentence_on_the_other_side() {
    let files = Files::new();
    let map = [paragraph("p", 1, "One a. Two b. Three c.", "Mot a. Hai b. Ba c.")];
    let pages = pages(&files, &["One a. Two b. Three c."], &["Mot a. Hai b.", "Ba c."], &map);
    let boxes = |text: &str, offset| pages.counterpart(&Quote { side: Side::Source, paragraph: "p".into(), text: text.into(), offset });
    let [two] = boxes("Two", 7).unwrap()[..] else { panic!("one line") };
    let whole = pages.documents[1].as_ref().unwrap().find(0, &desktop_core::library_search::Query::new("Hai b.").unwrap()).unwrap();
    assert!((two[0] - whole[0].boxes[0][0]).abs() < 1e-4 && (two[2] - whole[0].boxes[0][2]).abs() < 1e-4);
    // Over the line break.
    assert_eq!(boxes("Two b. Three", 7).unwrap().len(), 2);
    // All of it, or words that are not where they are said to be.
    assert_eq!(boxes("One a. Two b. Three c.", 0), None);
    assert_eq!(boxes("Two", 3), None);
}

#[test]
fn a_highlight_follows_its_words_in_a_new_translation() {
    let files = Files::new();
    let old = pages(&files, &["x"], &["mot mo hinh moi"], &[paragraph("p", 1, "x", "mot mo hinh moi")]).map;
    let new = |lines: &[&'static str], records: &[String]| pages(&files, &["x"], lines, records);
    let follow = |pages: &Pages, h: &Highlight| pages.follow(std::slice::from_ref(h), Some(&old)).remove(0);
    let marked = highlight("mo hinh", 4);

    // Nothing changed.
    let same = new(&["mot mo hinh moi"], &[paragraph("p", 1, "x", "mot mo hinh moi")]);
    assert_eq!(follow(&same, &marked), marked);

    // The same words on a page that was laid out again.
    let relaid = new(&["mot", "mo hinh moi"], &[record("p", 1, BOX, &[[0.1, 0.1, 0.9, 0.26]]).replace("source of p", "x").replace("bản dịch của p", "mot mo hinh moi")]);
    let h = follow(&relaid, &marked);
    let [x0, y0, ..] = boxes_of(&h)[0];
    assert!((h.offset, h.needs_review) == (4, None) && x0 < 0.13 && y0 > 0.13, "{h:?}");
    // Words the paragraph never had stay where they were marked.
    let odd = highlight("khong co", -1);
    assert_eq!(follow(&relaid, &odd), odd);

    let moved = new(&["chung toi gioi thieu", "mot mo hinh moi"], &[paragraph("p", 1, "x", "chung toi gioi thieu mot mo hinh moi")]);
    let h = follow(&moved, &marked);
    assert_eq!((h.offset, h.needs_review, h.rects.len()), (25, None, 1));
    let [x0, y0, x1, _] = boxes_of(&h)[0];
    assert!(x0 > 0.13 && x1 < 0.3 && y0 > 0.13, "{h:?}");
    // Once more changes nothing.
    assert_eq!(moved.follow(std::slice::from_ref(&h), None), std::slice::from_ref(&h));

    // Of equal words the one nearest to the old place.
    let twice = new(&["xet mo hinh A", "va mo hinh B"], &[paragraph("p", 1, "x", "xet mo hinh A va mo hinh B")]);
    assert_eq!((follow(&twice, &highlight("mo hinh", 13)).offset, follow(&twice, &highlight("mo hinh", 0)).offset), (17, 4));

    // The words are gone: the whole paragraph, to be looked at, with the note.
    let gone = new(&["mot kien truc moi"], &[paragraph("p", 1, "x", "mot kien truc moi")]);
    let h = follow(&gone, &Highlight { note: Some("giữ".into()), ..marked.clone() });
    assert_eq!((h.needs_review, h.note.as_deref(), boxes_of(&h)), (Some(true), Some("giữ"), vec![BOX]));
    assert_eq!(gone.follow(std::slice::from_ref(&h), None), [h]);

    // The same paragraph under another name.
    let renamed = new(&["day la mot mo hinh moi"], &[paragraph("q", 1, "x", "day la mot mo hinh moi")]);
    assert_eq!(follow(&renamed, &marked).paragraph_id, "q");
    // No such paragraph any more: it stays where it was.
    let lost = new(&["chuyen khac"], &[paragraph("q", 1, "x", "chuyen khac")]);
    let h = follow(&lost, &marked);
    assert_eq!((h.needs_review, &h.rects), (Some(true), &marked.rects));
    // Made without a map, and on the original, which does not change.
    let free = Highlight { paragraph_id: String::new(), ..marked.clone() };
    assert_eq!(follow(&lost, &free), free);
    let source = Highlight { side: Side::Source.into(), text: "x".into(), offset: 0, ..marked };
    assert_eq!(follow(&gone, &source), source);
}

// ---------- The file ----------

fn notes_file(book: &Path) -> PathBuf {
    book.with_file_name("paper-vi").join("notes.json")
}

fn on_disk(book: &Path) -> Vec<Value> {
    let file: Value = serde_json::from_slice(&std::fs::read(notes_file(book)).unwrap()).unwrap();
    assert_eq!(file["version"], 2);
    file["highlights"].as_array().unwrap().clone()
}

const FILE: &str = r#"{"version":2,"highlights":[
    {"id":"b","paragraph_id":"p2-0","side":"src","page":2,"color":"red","rects":[[0.17,0.11,0.6,0.13]],"text":"First paragraph","offset":-1,"note":"sai **rồi**","created_at":"2026-11-22"},
    {"id":"a","paragraph_id":"p1-1","side":"dst","page":1,"color":"green","rects":[[0.17,0.52,0.4,0.56]],"text":"Doan hai","offset":-1,"created_at":"2026-11-21"}]}"#;

impl Ui<'_> {
    /// A document with the notes of `FILE`, open.
    fn noted(cx: &mut TestAppContext) -> (Ui<'_>, PathBuf) {
        let mut ui = Ui::new(cx);
        let book = ui.book(None);
        std::fs::write(notes_file(&book), FILE).unwrap();
        ui.open(&book);
        ui.settle();
        (ui, book)
    }

    fn mark_first_line(&mut self) {
        let (from, to) = (self.at(Side::Source, 0, 99.0, 96.0), self.at(Side::Source, 0, 300.0, 96.0));
        self.drag(from, to);
        self.press("h");
    }

    fn colors(&mut self) -> Vec<HighlightColor> {
        self.read(|reader, cx| reader.highlights(cx).iter().map(|h| h.color).collect())
    }
}

#[gpui_kit::test]
fn every_change_is_in_the_file_and_what_was_there_stays_as_it_was(cx: &mut TestAppContext) {
    let (mut ui, book) = Ui::noted(cx);
    let before: Value = serde_json::from_str(FILE).unwrap();
    ui.mark_first_line();
    let highlights = on_disk(&book);
    assert_eq!(highlights[..2], before["highlights"].as_array().unwrap()[..]);
    let new = &highlights[2];
    assert_eq!((&new["paragraph_id"], &new["side"], &new["page"], &new["color"]), (&json!("p1-0"), &json!("src"), &json!(1), &json!("yellow")));
    assert!(new.get("note").is_none() && new.get("needs_review").is_none());
    // Opened again they are all there.
    ui.click("close-document");
    ui.open(&book);
    ui.settle();
    assert_eq!(ui.read(|reader, cx| reader.highlights(cx).len()), 3);
}

#[gpui_kit::test]
fn a_file_that_cannot_be_read_is_left_alone(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    std::fs::write(notes_file(&book), "{ hỏng").unwrap();
    ui.open(&book);
    ui.settle();
    ui.mark_first_line();
    assert!(ui.colors().is_empty());
    assert_eq!(std::fs::read_to_string(notes_file(&book)).unwrap(), "{ hỏng");
    ui.update(|reader, _, cx| reader.open_tab(Tab::Notes, cx));
    ui.frame();
    assert!(ui.shows("notes-broken"));
}

#[gpui_kit::test]
fn a_removed_highlight_comes_back_in_its_place(cx: &mut TestAppContext) {
    let (mut ui, book) = Ui::noted(cx);
    ui.update(|reader, window, cx| reader.unmark("b", window, cx));
    ui.frame();
    assert_eq!(on_disk(&book).len(), 1);
    ui.click("toast-action");
    assert_eq!(on_disk(&book).iter().map(|h| h["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["b", "a"]);
}

#[gpui_kit::test]
fn a_new_translation_moves_the_highlights(cx: &mut TestAppContext) {
    let (mut ui, book) = Ui::noted(cx);
    let map = super::reader::paragraphs();
    let translation = ui.read(|reader, _| reader.translation().cloned()).unwrap();
    // The marked words are in no paragraph of the new map any more.
    std::fs::write(book.with_file_name("paper-vi").join("paragraphs.json"), map.replace("bản dịch của p1-1", "chữ khác")).unwrap();
    ui.update(|reader, _, cx| reader.set_translation(translation, 0, cx));
    ui.settle();
    ui.wait_until("the highlight was followed", |_| on_disk(&book)[1].get("needs_review") == Some(&json!(true)));
    let [b, a] = &on_disk(&book)[..] else { panic!() };
    assert_eq!((b["rects"].as_array().unwrap()[0][0].as_f64(), a["page"].as_u64()), (Some(0.17), Some(1)));
}

// ---------- The panel and the card ----------

#[gpui_kit::test]
fn the_panel_lists_by_page_filters_and_goes_to_a_highlight(cx: &mut TestAppContext) {
    let (mut ui, book) = Ui::noted(cx);
    ui.click("Ghi chú");
    assert_eq!(ui.read(|reader, _| reader.tab()), Some(Tab::Notes));
    assert!(ui.shows(("note", 0usize)) && ui.shows(("note", 1usize)));
    ui.click(("note-text", 1usize));
    assert_eq!(ui.page(), 1);
    // Red is the third colour, after "all".
    ui.click(("notes-of", 3usize));
    assert!(ui.shows(("note", 0usize)) && !ui.shows(("note", 1usize)));
    ui.click(("notes-of", 0usize));
    ui.click("notes-with-note");
    assert!(ui.shows(("note", 0usize)) && !ui.shows(("note", 1usize)));
    ui.click(("note-delete", 0usize));
    assert_eq!(on_disk(&book).len(), 1);
}

#[gpui_kit::test]
fn a_note_shows_in_the_card_and_is_changed_there(cx: &mut TestAppContext) {
    let (mut ui, book) = Ui::noted(cx);
    ui.click("Ghi chú");
    ui.click(("note-edit", 1usize));
    let text = ui.read(|reader, cx| reader.note().read(cx).value().to_string());
    assert_eq!(text, "sai **rồi**");
    ui.type_text("!");
    ui.click("card-cancel");
    assert_eq!(on_disk(&book)[0]["note"], "sai **rồi**");
    ui.press("n");
    ui.type_text("!");
    ui.press(&main_key("enter"));
    assert_eq!(on_disk(&book)[0]["note"], "sai **rồi**!");
    // An empty note takes the note away and leaves the highlight.
    ui.press("n");
    ui.press(&main_key("a"));
    ui.press("backspace");
    ui.press(&main_key("enter"));
    assert!(on_disk(&book)[0].get("note").is_none());
}

#[gpui_kit::test]
fn a_note_that_is_too_long_stays_in_the_box(cx: &mut TestAppContext) {
    let (mut ui, book) = Ui::noted(cx);
    ui.update(|reader, window, cx| reader.edit_note_of("a", window, cx));
    ui.frame();
    let long = "a".repeat(crate::notes::LONGEST_NOTE + 1);
    ui.update(|reader, window, cx| reader.note().clone().update(cx, |note, cx| note.set_value(long, window, cx)));
    ui.click("card-save");
    assert!(ui.shows("note-error"));
    assert!(on_disk(&book)[1].get("note").is_none());
}

#[gpui_kit::test]
fn nothing_is_marked_without_a_translation(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.files.pdf("alone.pdf", &[super::reader::source_page()]);
    ui.open(&book);
    ui.settle();
    ui.mark_first_line();
    assert!(ui.colors().is_empty());
    assert!(ui.read(|reader, _| reader.has_bar()));
}

#[gpui_kit::test]
fn the_first_hint_goes_once_a_paragraph_was_clicked(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let long = super::reader::paragraphs().replace("bản dịch của p1-1", &"chữ ".repeat(40));
    let page = super::reader::source_page();
    let book = ui.files.book("paper", &[page], &[super::reader::translated_page()], &long, None);
    ui.open(&book);
    ui.settle();
    assert!(ui.shows("first-hint"));
    let at = ui.at(Side::Source, 0, 150.0, 98.0);
    ui.click_at(at);
    ui.press("escape");
    assert!(!ui.shows("first-hint"));
    assert!(ui.state(|state, _| state.settings().hints_seen.contains(&"paragraph".to_owned())));
}

#[test]
fn reading_order_is_by_page_then_from_the_top() {
    let at = |id: &str, page: u32, top: f64| Highlight { id: id.into(), page, rects: vec![[0.1, top, 0.2, top + 0.1].into()], ..highlight("x", 0) };
    let list = [at("c", 2, 0.1), at("b", 1, 0.5), at("a", 1, 0.2)];
    assert_eq!(in_reading_order(&list).iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
}

// ---------- Writing ----------

#[test]
fn a_file_that_changes_fast_is_written_a_few_times_and_ends_as_it_is_last() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (failures, mut failed) = tokio::sync::mpsc::unbounded_channel();
    let saver = Saver::new(failures);
    let written = Arc::new(Mutex::new(Vec::new()));
    for i in 0..100 {
        let written = written.clone();
        saver.save(runtime.handle(), Some("a".into()), "a", move || {
            let written = written.clone();
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                written.lock().unwrap().push(i);
                Ok(())
            }
        });
    }
    saver.save(runtime.handle(), None, "Không lưu được b", || async { Err("đĩa đầy".into()) });
    runtime.block_on(saver.finish());
    let written = written.lock().unwrap();
    assert!(written.len() < 10 && written.last() == Some(&99), "{written:?}");
    assert_eq!(failed.try_recv().unwrap(), "Không lưu được b: đĩa đầy");
}

// ---------- The notebook ----------

impl Ui<'_> {
    /// The notebook with the highlights of `FILE`.
    fn notebook(cx: &mut TestAppContext) -> (Ui<'_>, PathBuf) {
        let (mut ui, book) = Ui::noted(cx);
        ui.click("close-document");
        ui.click("Sổ tay");
        ui.wait_until("the notebook is read", |ui| ui.shows("a") || ui.shows("notebook-empty"));
        (ui, book)
    }
}

#[gpui_kit::test]
fn the_notebook_filters_and_opens_a_highlight_where_it_is(cx: &mut TestAppContext) {
    let (mut ui, _) = Ui::notebook(cx);
    assert!(ui.shows(("notebook-title", 0usize)) && ui.shows("a") && ui.shows("b"));
    // Red.
    ui.click(("notebook-of", 3usize));
    assert!(!ui.shows("a") && ui.shows("b"));
    ui.click("open-b");
    ui.settle();
    assert_eq!(ui.page(), 1);
}

#[gpui_kit::test]
fn the_notebook_removes_from_the_file_and_brings_back(cx: &mut TestAppContext) {
    let (mut ui, book) = Ui::notebook(cx);
    let ids = |book: &Path| on_disk(book).iter().map(|h| h["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    ui.click("delete-b");
    assert!(!ui.shows("b"));
    assert_eq!(ids(&book), ["a"]);
    ui.click("toast-action");
    assert!(ui.shows("b"));
    assert_eq!(ids(&book), ["b", "a"]);
}

#[gpui_kit::test]
fn an_empty_notebook_leads_back_to_the_library(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.click("Sổ tay");
    ui.wait_until("the notebook is read", |ui| ui.shows("notebook-empty"));
    ui.click("notebook-back");
    assert!(!ui.shows("notebook-empty"));
}

#[test]
fn a_part_of_a_page_around_a_highlight() {
    let area = crate::notebook::around(&[[0.2, 0.2, 0.4, 0.25], [0.1, 0.26, 0.3, 0.3]]).unwrap();
    assert!(area.iter().zip([0.088, 0.188, 0.412, 0.312]).all(|(a, b)| (a - b).abs() < 1e-5), "{area:?}");
    assert_eq!(crate::notebook::around(&[]), None);
    let files = Files::new();
    let document = Document::open(&files.pdf("a.pdf", &[super::reader::source_page()])).unwrap();
    let (image, ratio) = document.part(0, [0.1, 0.1, 0.5, 0.2], 480.0).unwrap();
    assert!((ratio - 3.0).abs() < 0.01 && (image.size(0).width.0 - 480).abs() <= 1);
}
