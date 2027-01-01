//! Opening documents, the library entry they get, and what shows around the pages.

use desktop_core::recents::{RecentEntry, RecentStatus, read_recents};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{ScrollDelta, ScrollEvent, TestAppContext, point, px};

use super::Ui;
use super::pdf::Page;
use super::reader::{PAGES, main_key, paragraphs, source_page, translated_page};
use crate::reader::opening::Translation;
use crate::reader::sidebar::Tab;
use crate::reader::{ReaderEvent, Side};
use crate::shell::{Screen, View};
use crate::translate::Want;

impl Ui<'_> {
    pub fn library(&self) -> Vec<RecentEntry> {
        read_recents(&self.home.path().join("recents.json"))
    }

    pub fn book(&mut self, pages: Option<&str>) -> std::path::PathBuf {
        self.files.book("paper", &vec![source_page(); PAGES], &vec![translated_page(); PAGES], &paragraphs(), pages)
    }

    pub fn page(&mut self) -> usize {
        self.read(|reader, cx| reader.reading_page(cx))
    }

    pub fn shows_text(&mut self, label: &str) -> bool {
        self.window(|window, _| window.try_find_by_label(label).is_some())
    }

    fn found(&mut self) -> usize {
        self.read(|reader, _| reader.found().len())
    }
}

#[gpui_kit::test]
fn a_document_enters_the_library_and_opens_where_it_was_left(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    let entry = ui.library().remove(0);
    assert_eq!((entry.status, entry.title_vi.as_deref(), entry.total_pages), (RecentStatus::Ok, Some("Một bài báo"), Some(PAGES as u32)));
    ui.update(|reader, _, cx| reader.go_to_page(6, cx));
    ui.wait_until("the page is written", |ui| ui.library()[0].last_page == Some(7));

    // Leaving writes the last page at once.
    ui.update(|reader, _, cx| reader.go_to_page(8, cx));
    ui.click("close-document");
    assert_eq!(ui.shell.read_with(ui.cx, |shell, _| shell.screen()), Screen::View(View::Library));
    ui.wait_until("the page is written", |ui| ui.library()[0].last_page == Some(9));

    ui.open(&book);
    ui.settle();
    assert_eq!(ui.page(), 8);
    assert!(ui.aligned());
    ui.click("toast-action");
    assert_eq!(ui.page(), 0);
}

#[gpui_kit::test]
fn a_pdf_without_a_translation_offers_to_make_one(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let pdf = ui.files.pdf("alone.pdf", &[source_page(), source_page()]);
    ui.open(&pdf);
    ui.wait_until("the page is drawn", |ui| ui.read(|reader, cx| reader.pane(Side::Source).read(cx).is_drawn()));
    assert_eq!(ui.library()[0].status, RecentStatus::New);
    let reader = ui.reader();
    let mut events = ui.cx.events::<ReaderEvent, _>(&reader);
    ui.click("translate-document");
    assert_eq!(events.try_recv().unwrap(), ReaderEvent::Translate(Want::Rest));
}

#[gpui_kit::test]
fn a_broken_file_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let bad = ui.files.write("bad.pdf", "not a pdf");
    ui.open(&bad);
    ui.wait_until("the error shows", |ui| ui.read(|reader, cx| reader.pane(Side::Source).read(cx).error().is_some()));
    assert!(ui.read(|reader, cx| reader.pane(Side::Source).read(cx).error().unwrap().contains("bad.pdf")));
}

#[gpui_kit::test]
fn several_files_only_go_into_the_library_and_other_files_nowhere(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let (a, b) = (ui.files.pdf("a.pdf", &[source_page()]), ui.files.pdf("b.PDF", &[source_page()]));
    let text = ui.files.write("a.txt", "a");
    ui.open_all(std::slice::from_ref(&text));
    assert!(ui.shell.read_with(ui.cx, |shell, _| shell.reader().is_none()));
    ui.open_all(&[a, text, b]);
    ui.wait_until("both are in the library", |ui| ui.library().len() == 2);
    assert!(ui.shell.read_with(ui.cx, |shell, _| shell.reader().is_none()));
}

#[gpui_kit::test]
fn a_new_translation_takes_the_place_of_the_old_one_without_an_empty_moment(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    ui.update(|reader, _, cx| reader.go_to_page(4, cx));
    ui.settle();
    let old = ui.read(|reader, _| reader.cache().page(Side::Translation, 4).unwrap().version);
    // Shorter than before.
    ui.files.book("paper", &vec![source_page(); PAGES], &vec![translated_page(); 5], &paragraphs(), None);
    ui.update(|reader, _, cx| {
        let translation: Translation = reader.translation().cloned().unwrap();
        reader.set_translation(translation, 0, cx);
    });
    ui.wait_until("the new file is there", |ui| {
        // Something is on screen at every moment.
        assert!(ui.read(|reader, cx| {
            let pane = reader.pane(Side::Translation).read(cx);
            pane.document().is_some() && reader.cache().page(Side::Translation, pane.reading_page()).is_some()
        }));
        ui.read(|reader, cx| reader.pane(Side::Translation).read(cx).layout().page_count() == 5)
    });
    ui.settle();
    assert_eq!(ui.page(), 4);
    assert!(ui.read(|reader, _| reader.cache().page(Side::Translation, 4).unwrap().version) > old);
}

#[gpui_kit::test]
fn a_page_nobody_translated_says_so_and_offers_its_chapter(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.book(Some("1-2"));
    let book = ui.files.pdf_with_outline("paper.pdf", &vec![source_page(); PAGES], &[("Opening", 0, 0), ("Middle", 2, 0)]);
    ui.open(&book);
    ui.settle();
    ui.wait_until("the chapters are read", |ui| ui.read(|reader, cx| reader.pane(Side::Translation).read(cx).partial().is_some()));
    assert!(!ui.shows(("untranslated", 0usize)));
    ui.update(|reader, _, cx| reader.go_to_page(3, cx));
    ui.frame();
    assert!(ui.shows(("untranslated", 3usize)));
    let reader = ui.reader();
    let mut events = ui.cx.events::<ReaderEvent, _>(&reader);
    ui.click(("translate-page", 3usize));
    assert_eq!(events.try_recv().unwrap(), ReaderEvent::Translate(Want::ChapterOf(3)));
}

#[gpui_kit::test]
fn a_page_number_goes_there_and_nonsense_goes_nowhere(cx: &mut TestAppContext) {
    let mut ui = Ui::reading(cx);
    for (typed, page) in [("5", 4), ("99", 4), ("abc", 4), ("0", 4), (" 2 ", 1)] {
        let field = ui.window(|window, _| window.find_by_label("Số trang").bounds());
        ui.click_at(field.center());
        ui.press(&main_key("a"));
        ui.type_text(typed);
        ui.press("enter");
        assert_eq!(ui.page(), page, "{typed}");
    }
}

#[gpui_kit::test]
fn the_page_bar_leaves_while_scrolling_and_comes_back(cx: &mut TestAppContext) {
    let mut ui = Ui::reading(cx);
    assert!(ui.shows("page-bar"));
    ui.wheel(Side::Source, 300.0);
    ui.window(|window, cx| window.render_frame(cx));
    assert!(!ui.shows("page-bar"));
    ui.frame();
    ui.frame();
    assert!(ui.shows("page-bar"));
}

#[gpui_kit::test]
fn focus_mode_leaves_only_the_pages(cx: &mut TestAppContext) {
    let mut ui = Ui::reading(cx);
    ui.press("f");
    assert!(!ui.shows("tools") && !ui.shows("close-document"));
    assert!(ui.shows("focus-exit"));
    for _ in 0..6 {
        ui.frame();
    }
    assert!(!ui.shows("focus-exit"));
    ui.move_to(point(px(400.0), px(50.0)));
    assert!(ui.shows("focus-exit"));
    ui.press("escape");
    assert!(ui.shows("tools"));
}

#[gpui_kit::test]
fn a_narrow_window_shows_one_side_and_a_swipe_the_other(cx: &mut TestAppContext) {
    let mut ui = Ui::sized(cx, 600.0);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    assert_eq!(ui.read(|reader, _| reader.solo()), Some(Side::Translation));
    ui.update(|reader, _, cx| reader.go_to_page(3, cx));
    ui.press(&main_key("shift-l"));
    let swipe = |ui: &mut Ui, dx: f32| {
        for _ in 0..3 {
            ui.window(|window, cx| {
                let event = ScrollEvent { position: point(px(300.0), px(400.0)), delta: ScrollDelta::Pixels(point(px(dx), px(0.0))), ..Default::default() };
                window.dispatch_event(gpui_kit::PlatformInput::Scroll(event), cx);
            });
        }
        ui.frame();
    };
    swipe(&mut ui, 40.0);
    assert_eq!(ui.read(|reader, _| reader.solo()), Some(Side::Source));
    assert_eq!(ui.page(), 3);
    ui.press(&main_key("shift-2"));
    assert_eq!(ui.read(|reader, _| reader.solo()), Some(Side::Translation));
}

#[gpui_kit::test]
fn the_card_is_a_drawer_in_a_narrow_window(cx: &mut TestAppContext) {
    let mut ui = Ui::sized(cx, 600.0);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    let at = ui.at(Side::Translation, 0, 150.0, 120.0);
    ui.click_at(at);
    let card = ui.window(|window, _| window.find("paragraph-card").bounds());
    assert_eq!((card.left(), card.right(), card.bottom()), (px(0.0), px(600.0), px(900.0)));
}

#[gpui_kit::test]
fn searching_goes_from_place_to_place_on_either_side(cx: &mut TestAppContext) {
    let mut ui = Ui::reading(cx);
    ui.update(|reader, _, cx| reader.go_to_page(5, cx));
    ui.press(&main_key("f"));
    assert_eq!(ui.read(|reader, _| reader.tab()), Some(Tab::Find));
    ui.type_text("doan hai");
    ui.wait_until("every page is searched", |ui| ui.found() == PAGES);
    ui.settle();
    // From the page being read on.
    let at = |ui: &mut Ui| ui.read(|reader, _| reader.found_at());
    assert_eq!((at(&mut ui), ui.page()), (Some(5), 5));
    ui.press("enter");
    assert_eq!(at(&mut ui), Some(6));
    ui.press(&main_key("shift-g"));
    ui.press(&main_key("shift-g"));
    assert_eq!(at(&mut ui), Some(4));
    ui.click("Bản gốc");
    ui.wait_until("the other side is searched", |ui| !ui.read(|reader, _| reader.is_searching()));
    assert_eq!(ui.found(), 0);
    ui.press(&main_key("f"));
    ui.type_text("LINE");
    ui.wait_until("the original is searched", |ui| ui.found() == 2 * PAGES);
    // Two lines of 18 px, whole: a squeezed row cuts the marks under the last one.
    let heights: Vec<f32> = ui.window(|window, _| window.find_all("found-words").iter().map(|words| words.bounds().size.height.as_f32()).collect());
    assert!(!heights.is_empty() && heights.iter().all(|height| *height == 36.0), "{heights:?}");
    ui.press("escape");
    assert_eq!(ui.found(), 0);
}

#[gpui_kit::test]
fn the_table_of_contents_and_the_pictures_lead_to_their_page(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.book(None);
    let book = ui.files.pdf_with_outline("paper.pdf", &vec![source_page(); PAGES], &[("Opening", 0, 0), ("Middle", 6, 0)]);
    ui.open(&book);
    ui.settle();
    ui.press(&main_key("\\"));
    ui.wait_until("the table of contents is read", |ui| ui.shows(("entry", 1usize)));
    ui.click(("entry", 1usize));
    assert_eq!(ui.page(), 6);
    ui.click("Các trang");
    ui.wait_until("the pictures are drawn", |ui| ui.shows(("page", 2usize)));
    ui.click(("page", 2usize));
    assert_eq!(ui.page(), 2);
    assert!(ui.shows_text("Trang 3"));
}

#[gpui_kit::test]
fn a_large_page_is_drawn_in_tiles_as_sharp_as_a_small_one(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.files.book("paper", &[Page { size: (1200, 1600), ..source_page() }], &[translated_page()], &paragraphs(), None);
    ui.open(&book);
    ui.settle();
    ui.update(|reader, _, cx| reader.zoom_by(5.0, Side::Source, None, cx));
    ui.settle();
    let whole = ui.read(|reader, cx| {
        let pane = reader.pane(Side::Source).read(cx);
        reader.cache().page(Side::Source, 0).unwrap().scale / (pane.layout().scale() * pane.layout().device_scale())
    });
    assert!(whole < 1.0, "the picture under the tiles is a coarse one: {whole}");
    assert!(ui.read(|reader, cx| reader.pane(Side::Source).read(cx).tiles_in_view() > 0));
}

#[gpui_kit::test]
fn a_file_that_takes_long_to_open_says_why_that_may_be(cx: &mut TestAppContext) {
    let mut ui = Ui::reading(cx);
    let reader = ui.reader();
    ui.window(|_, cx| reader.read(cx).pane(Side::Source).clone().update(cx, |pane, cx| pane.set_loading(cx)));
    ui.frame();
    assert!(!ui.shows("pane-slow"));
    ui.cx.executor().advance_clock(crate::ui::SLOW_READ);
    ui.frame();
    assert!(ui.shows("pane-slow"));
}
