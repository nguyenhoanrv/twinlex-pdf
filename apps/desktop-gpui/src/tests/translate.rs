//! The dialogs that start a translation.

use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;

use super::Ui;
use super::reader::{PAGES, source_page};
use crate::queue::jobs::{Again, Kind};
use crate::translate::Want;
use crate::translate::batch::{self, BatchDoc};

impl Ui<'_> {
    /// Opens the dialog on the open document, and waits until its text is counted.
    fn open_translate(&mut self, want: Want) {
        let shell = self.shell.clone();
        self.window(|window, cx| shell.update(cx, |shell, cx| shell.open_translate(want, window, cx)));
        self.frame();
        assert!(self.shows("translate-dialog"));
    }

    fn page_text(&mut self) -> String {
        self.window(|window, cx| window.focused_input(cx).map(|input| input.value(cx).to_string())).unwrap_or_default()
    }

    /// Kind, pages and what happens to pages that are there of the job that works or waits.
    fn ordered(&mut self) -> (Kind, Option<String>, Option<Again>) {
        self.queue(|queue, _| {
            let job = &queue.jobs().all()[0];
            assert!(job.order.estimate.is_some());
            (job.kind, job.order.pages.clone(), job.order.options.again)
        })
    }

    fn is_open(&mut self) -> bool {
        self.window(|window, cx| window.has_active_dialog(cx))
    }
}

/// A book in chapters without a translation.
fn chapters(ui: &mut Ui) -> std::path::PathBuf {
    let book = ui.files.pdf_with_outline("chapters.pdf", &vec![source_page(); PAGES], &[("One", 0, 0), ("Two", 3, 0), ("Three", 6, 0)]);
    ui.open(&book);
    ui.settle();
    book
}

#[gpui_kit::test]
fn a_whole_document_is_translated_from_its_first_screen(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::untranslated(cx);
    ui.open(&book);
    ui.settle();
    ui.click("translate-document");
    assert!(ui.shows("estimate") && !ui.shows("translate-pages"));
    ui.click("start-translate");
    assert!(!ui.is_open());
    assert_eq!(ui.ordered(), (Kind::Translate, None, None));
    ui.until_translating();
    core.go();
    ui.until_idle();
}

#[gpui_kit::test]
fn chapters_and_typed_pages_are_added_up(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.with_core();
    chapters(&mut ui);
    ui.open_translate(Want::Rest);
    ui.click("scope-pick");
    ui.click("chapter-1");
    ui.click("translate-pages");
    ui.type_text("40");
    // Wrong pages do not start, and Enter says why.
    ui.press("enter");
    assert!(ui.is_open());
    ui.press("backspace");
    ui.press("backspace");
    ui.type_text("1, 8");
    ui.press("enter");
    assert!(!ui.is_open());
    // Of a book without a translation it is the first one, of these pages.
    assert_eq!(ui.ordered(), (Kind::Translate, Some("1,4-6,8".into()), None));
}

#[gpui_kit::test]
fn the_chapter_of_a_page_is_chosen_and_a_page_alone_is_not(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.with_core();
    chapters(&mut ui);
    ui.open_translate(Want::ChapterOf(4));
    ui.click("translate-pages");
    assert_eq!(ui.page_text(), "");
    ui.click("cancel-translate");
    ui.open_translate(Want::Page(4));
    ui.click("translate-pages");
    assert_eq!(ui.page_text(), "5");
    ui.click("start-translate");
    assert_eq!(ui.ordered(), (Kind::Translate, Some("5".into()), None));
}

#[gpui_kit::test]
fn pages_with_a_translation_are_translated_again_only_when_chosen(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.with_core();
    let book = ui.book(Some("1-4"));
    ui.open(&book);
    ui.settle();
    // What is left comes first.
    ui.open_translate(Want::Rest);
    ui.click("start-translate");
    assert_eq!(ui.ordered(), (Kind::Append, Some(format!("5-{PAGES}")), None));
    let id = ui.queue(|queue, _| queue.jobs().all()[0].id.clone());
    ui.until_translating();
    ui.queue(|queue, cx| queue.stop(&id, cx));
    ui.until_idle();
    ui.queue(|queue, cx| queue.remove(&id, cx));

    ui.open_translate(Want::Page(1));
    assert!(ui.shows("translate-summary") && ui.shows("new-sentences"));
    ui.click("new-sentences");
    ui.click("start-translate");
    assert_eq!(ui.ordered(), (Kind::Append, Some("2".into()), Some(Again::Fresh)));
}

#[gpui_kit::test]
fn without_a_model_nothing_starts(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    ui.open_translate(Want::Rest);
    assert!(ui.shows("blocker"));
    ui.click("blocker-settings");
    assert!(ui.shows("save-settings"), "the settings open over it");
}

#[gpui_kit::test]
fn the_model_is_chosen_in_the_dialog(cx: &mut TestAppContext) {
    let (mut ui, _core, book) = Ui::untranslated(cx);
    ui.open(&book);
    ui.settle();
    ui.open_translate(Want::Rest);
    ui.choose("translate-model", "big");
    assert_eq!(ui.state(|state, _| state.settings().model.clone()), "openai/big");
    ui.choose("translate-model", "Thêm");
    assert!(ui.shows("model-provider") && !ui.shows("translate-dialog"));
    ui.click("model-form-back");
    assert!(ui.shows("translate-dialog"));
    ui.click("start-translate");
    assert_eq!(ui.queue(|queue, _| queue.jobs().all()[0].order.options.model.clone()).as_deref(), Some("openai/big"));
}

#[gpui_kit::test]
fn several_documents_go_into_the_queue_together(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.with_core();
    let doc = |pdf: std::path::PathBuf, skip| BatchDoc { title: pdf.file_stem().unwrap().to_string_lossy().into(), pdf: pdf.to_str().unwrap().into(), skip };
    let docs = vec![
        doc(ui.files.pdf("one.pdf", &[source_page()]), None),
        doc(ui.files.pdf("two.pdf", &[source_page(), source_page()]), None),
        doc(ui.files.pdf("three.pdf", &[source_page()]), Some("Trong hàng đợi.")),
        doc(ui.files.write("broken.pdf", "hello"), None),
    ];
    ui.window(|window, cx| batch::open(docs, window, cx));
    ui.wait_until("all are counted", |ui| {
        ui.click("start-batch");
        !ui.is_open()
    });
    let pdfs = ui.queue(|queue, _| queue.jobs().all().iter().map(|job| (job.order.pdf.rsplit('/').next().unwrap().to_owned(), job.order.page_count)).collect::<Vec<_>>());
    assert_eq!(pdfs, [("one.pdf".to_owned(), Some(1)), ("two.pdf".to_owned(), Some(2))]);
}
