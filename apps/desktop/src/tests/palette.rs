//! The box that finds documents, words and commands.

use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;
use super::reader::main_key;
use crate::shell::{Screen, View};

impl Ui<'_> {
    fn palette(&mut self, query: &str) {
        self.press(&main_key("k"));
        self.window(|window, cx| window.input(query, cx));
        self.frame();
        self.frame();
    }

    pub fn has_dialog(&mut self) -> bool {
        self.window(|window, cx| window.has_active_dialog(cx))
    }
}

#[gpui_kit::test]
fn documents_open_by_their_name_without_accents(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    ui.click("close-document");
    ui.wait_until("the library is read", |ui| ui.shows(("book", 0usize)));
    ui.palette("mot bai");
    ui.press("enter");
    ui.settle();
    assert!(!ui.has_dialog());
    assert!(ui.read(|reader, _| reader.path().ends_with("paper.pdf")));
}

#[gpui_kit::test]
fn commands_open_their_dialogs(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.palette("xem phim tat");
    ui.press("enter");
    ui.frame();
    assert!(ui.has_dialog());
}

#[gpui_kit::test]
fn words_in_a_translation_lead_to_their_paragraph(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    ui.click("close-document");
    let paragraph = super::reader::paragraphs();
    let map: serde_json::Value = serde_json::from_str(&paragraph).unwrap();
    let last = map["paragraphs"].as_array().unwrap().last().unwrap().clone();
    ui.wait_until("the library is read", |ui| ui.shows(("book", 0usize)));
    ui.palette(last["dst_text"].as_str().unwrap());
    ui.press("enter");
    ui.settle();
    assert_eq!(ui.page() as u64 + 1, last["page"].as_u64().unwrap());
}

#[gpui_kit::test]
fn commands_run_after_the_box_closed(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.palette("di toi thong");
    ui.press("enter");
    assert_eq!(ui.shell.read_with(ui.cx, |shell, _| shell.screen()), Screen::View(View::Stats));
    assert!(!ui.has_dialog());
    ui.palette("cai dat ung");
    ui.press("enter");
    assert!(ui.has_dialog() && ui.shows("notify"));
    ui.press("escape");
    ui.palette("không có gì như thế");
    assert!(ui.shows("palette-empty"));
    ui.press("escape");
    ui.press("escape");
    assert!(!ui.has_dialog());
}

#[gpui_kit::test]
fn commands_of_the_reader_reach_it(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    ui.palette("tập trung");
    ui.press("enter");
    assert!(ui.read(|reader, _| reader.in_focus_mode()));
}
