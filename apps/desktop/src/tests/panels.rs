//! The panels with the terms and with what the core says about a translation.

use desktop_core::sidecar_files::{ReviewStatus, parse_review};
use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;
use serde_json::json;

use super::Ui;
use super::reader::main_key;
use crate::reader::editing::Standing;
use crate::reader::sidebar::Tab;

const REVIEW: &str = r#"{"run_id":"r1","status":"changed","source_key":"two","draft":"Dòng nháp","final":"Một dòng ngắn"}
{"run_id":"r1","status":"changed","source_key":"gone","draft":"Mất","final":"Đoạn đã mất","reason":"reference kept verbatim"}
{"run_id":"r1","status":"rejected","source_key":"one","draft":"a","edited":"b","reason":"numbers"}
"#;

#[gpui_kit::test]
fn the_translation_panel_leads_to_what_should_be_checked(cx: &mut TestAppContext) {
    let (mut ui, _, _) = Ui::editing(cx, |book| {
        book.put("review.jsonl", REVIEW);
        book.change_result(|result| result["run_ids"] = json!(["r1"]));
    });
    assert_eq!(parse_review(REVIEW.as_bytes(), &["r1".to_owned()].into()).iter().filter(|entry| entry.status == ReviewStatus::Changed).count(), 2);
    ui.update(|reader, _, cx| reader.open_tab(Tab::Report, cx));
    ui.frame();
    assert!(ui.shows("cost-card") && ui.shows("passes-card") && ui.shows(("check", 0usize)) && !ui.shows(("check", 1usize)));
    ui.click("open-review");
    assert!(ui.shows("review-dialog") && ui.shows(("reviewed", 0usize)) && ui.shows(("reviewed", 1usize)));
    // The second page of the list is of paragraphs that are gone: there is nowhere to go.
    ui.click(("review-page", 2usize));
    assert!(!ui.shows(("reviewed", 1usize)) && !ui.shows(("review-go", 0usize)));
    ui.click(("review-page", 1usize));
    ui.click(("review-go", 0usize));
    assert!(!ui.window(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn pages_that_nobody_read_are_named_and_lead_there(cx: &mut TestAppContext) {
    let (mut ui, _, _) = Ui::editing(cx, |book| book.change_result(|result| result["unread_pages"] = json!([2])));
    ui.update(|reader, _, cx| reader.open_tab(Tab::Report, cx));
    ui.frame();
    assert!(ui.shows_text("Có trang ảnh chưa được dịch, Tr. 2: Trang 2 là ảnh và chưa được đọc chữ, nên vẫn là nội dung gốc."));
    assert_eq!(ui.page(), 0);
    ui.click(("check", 0usize));
    assert_eq!(ui.page(), 1);
}

#[gpui_kit::test]
fn a_document_without_a_translation_says_so_in_both_panels(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let path = ui.files.pdf("alone.pdf", &[super::reader::source_page()]);
    ui.open(&path);
    ui.settle();
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    assert!(!ui.shows("terms-count"));
    ui.update(|reader, _, cx| reader.open_tab(Tab::Report, cx));
    ui.frame();
    assert!(ui.shows("report-translate") && !ui.shows("report"));
}

fn terms(book: &super::editing::Book) -> String {
    std::fs::read_to_string(book.dir().join("glossary-user.csv")).unwrap_or_default()
}

#[gpui_kit::test]
fn terms_are_changed_in_the_table(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    assert!(ui.shows_text("2 thuật ngữ") && ui.shows(("term", 1usize)));
    ui.click(("term", 0usize));
    assert_eq!(ui.field(), "chú ý");
    // Escape leaves it as it was.
    ui.press("end");
    ui.type_text(" xyz");
    ui.press("escape");
    assert!(ui.shows(("term", 0usize)) && terms(&book).is_empty());
    // An empty one is not kept.
    ui.click(("term", 0usize));
    ui.press(&main_key("a"));
    ui.press("backspace");
    ui.press("enter");
    assert!(!ui.shows(("term", 0usize)) && terms(&book).is_empty());
    ui.type_text("tập trung");
    ui.press("enter");
    assert!(ui.shows(("term", 0usize)) && terms(&book).contains("attention,tập trung"));
    assert!(ui.shows_text("2 thuật ngữ · 1 đã sửa"));
    assert_eq!(ui.standing(), Some(Standing::Rebuild(1)));
    // Going elsewhere keeps what was written. Only a window in front loses the focus.
    ui.window(|window, _| window.activate_window());
    ui.frame();
    ui.click(("term", 1usize));
    ui.press("end");
    ui.type_text(" mới");
    ui.update(|reader, window, cx| window.focus(&gpui_kit::Focusable::focus_handle(reader, cx), cx));
    ui.frame();
    assert!(terms(&book).contains("layer,tầng mới"));
    ui.click(("term-reset", 0usize));
    assert!(!terms(&book).contains("attention"));
}

#[gpui_kit::test]
fn a_new_term_must_not_be_there_already(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    ui.press_label("Thuật ngữ gốc mới");
    ui.type_text("Attention");
    ui.press("tab");
    ui.type_text("x");
    ui.press("enter");
    assert!(ui.shows("term-problem") && terms(&book).is_empty());
    ui.press_label("Thuật ngữ gốc mới");
    ui.press(&main_key("a"));
    ui.type_text("token");
    assert!(!ui.shows("term-problem"));
    ui.click("term-add");
    assert!(terms(&book).contains("token,x") && ui.shows(("term", 2usize)));
}

#[gpui_kit::test]
fn terms_are_saved_as_a_file(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    ui.click("export-terms");
    let dest = book.0.with_file_name("bang.csv");
    let to = dest.clone();
    ui.cx.simulate_new_path_selection(move |_| Some(to));
    ui.wait_until("the file is written", |_| dest.exists());
    assert!(std::fs::read_to_string(dest).unwrap().contains("attention,chú ý"));
}

#[gpui_kit::test]
fn files_of_different_writes_are_told_once(cx: &mut TestAppContext) {
    let (mut ui, _, _) = Ui::editing(cx, |book| book.change_result(|result| result["book_rev"] = json!(2)));
    ui.frame();
    assert_eq!(ui.window(|window, cx| window.notifications(cx).len()), 1);
}
