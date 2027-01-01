//! Translating with a core that only pretends to, from the queue to the pages.

use std::path::Path;

use desktop_core::recents::RecentStatus;
use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;

use super::Ui;
use super::core::Core;
use crate::queue::Queue;
use crate::queue::jobs::{Options, Order, Phase};

pub fn order(pdf: &Path) -> Order {
    Order {
        pdf: pdf.to_str().unwrap().into(),
        out_dir: pdf.with_file_name(format!("{}-vi", pdf.file_stem().unwrap().to_str().unwrap())).to_str().unwrap().into(),
        pages: None,
        page_count: None,
        options: Options { model: Some("openai/small".into()), ..Default::default() },
        earlier_models: Vec::new(),
        estimate: None,
    }
}

impl<'a> Ui<'a> {
    /// A document without a translation, and the core that will make it.
    pub fn untranslated(cx: &'a mut TestAppContext) -> (Self, Core, std::path::PathBuf) {
        let mut ui = Ui::new(cx);
        let core = ui.with_core();
        let book = ui.book(None);
        core.makes(&book);
        (ui, core, book)
    }

    pub fn queue<R>(&mut self, f: impl FnOnce(&mut Queue, &mut gpui_kit::Context<Queue>) -> R) -> R {
        let result = self.window(|_, cx| Queue::global(cx).update(cx, f));
        self.frame();
        result
    }

    /// Waits until the core works on the first job.
    pub fn until_translating(&mut self) {
        self.wait_until("the core works", |ui| ui.queue(|queue, _| queue.jobs().active().is_some_and(|job| job.percent == 40.0)));
    }

    pub fn until_idle(&mut self) {
        self.wait_until("the queue is idle", |ui| ui.queue(|queue, _| queue.jobs().active().is_none()));
        self.frame();
    }
}

#[gpui_kit::test]
fn a_translation_shows_in_the_open_document(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::untranslated(cx);
    ui.open(&book);
    ui.settle();
    assert!(ui.shows("no-translation"));
    ui.queue(|queue, cx| queue.translate(order(&book), cx));
    ui.until_translating();
    assert!(ui.shows("translation-runs"));
    core.go();
    ui.until_idle();
    ui.wait_until("the translation is open", |ui| ui.read(|reader, _| reader.translation().is_some()));
    ui.settle();
    assert!(ui.shows("toast-action") || ui.window(|window, cx| !window.notifications(cx).is_empty()));
    ui.queue(|queue, _| assert!(queue.jobs().all().is_empty()));
    // The key goes through the file, never through the arguments.
    let runs = core.runs();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].contains("--model openai/small") && runs[0].contains("--env-file") && !runs[0].contains("not-a-real-key"));
}

#[gpui_kit::test]
fn documents_are_translated_one_after_the_other(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::untranslated(cx);
    let second = ui.files.pdf("second.pdf", &[super::reader::source_page()]);
    ui.click("Hàng đợi");
    assert!(ui.shows("queue-empty"));
    ui.queue(|queue, cx| (queue.translate(order(&book), cx), queue.translate(order(&second), cx)));
    ui.until_translating();
    let waiting = ui.queue(|queue, _| queue.jobs().waiting().map(|job| job.id.clone()).collect::<Vec<_>>());
    assert_eq!(waiting.len(), 1);
    assert!(ui.shows("working-job") && ui.shows(format!("waiting-{}", waiting[0]).into_id()));
    // Out of the queue and back.
    ui.click(format!("unqueue-{}", waiting[0]).into_id());
    assert_eq!(ui.queue(|queue, _| queue.jobs().waiting().count()), 0);
    ui.click("toast-action");
    assert_eq!(ui.queue(|queue, _| queue.jobs().waiting().count()), 1);
    core.go();
    ui.wait_until("the second one runs", |_| core.runs().len() == 2);
    assert!(core.runs()[1].contains("second.pdf"));
    ui.wait_until("the library knows", |ui| ui.library().iter().any(|entry| entry.pdf == book.to_str().unwrap() && entry.status == RecentStatus::Ok));
    let id = ui.queue(|queue, _| queue.jobs().active().unwrap().id.clone());
    ui.queue(|queue, cx| queue.stop(&id, cx));
    ui.until_idle();
}

#[gpui_kit::test]
fn stopping_takes_two_presses(cx: &mut TestAppContext) {
    let (mut ui, _core, book) = Ui::untranslated(cx);
    ui.click("Hàng đợi");
    ui.queue(|queue, cx| queue.translate(order(&book), cx));
    ui.until_translating();
    ui.click("stop-job");
    assert!(ui.queue(|queue, _| queue.jobs().active().is_some_and(|job| job.phase == Phase::Running)));
    ui.click("stop-job");
    ui.until_idle();
    let id = ui.queue(|queue, _| {
        let job = &queue.jobs().all()[0];
        assert_eq!(job.phase, Phase::Cancelled);
        job.id.clone()
    });
    assert!(ui.shows(format!("stopped-{id}").into_id()));
    // Nothing was translated: the library says so and nothing worse.
    assert!(ui.library().iter().all(|entry| entry.status != RecentStatus::Error));
    ui.click(format!("dismiss-{id}").into_id());
    assert!(ui.shows("queue-empty"));
}

#[gpui_kit::test]
fn a_failure_is_explained_and_tried_again(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::untranslated(cx);
    ui.open(&book);
    ui.settle();
    ui.queue(|queue, cx| queue.translate(Order { options: Options { ignore_cache: true, ..order(&book).options }, ..order(&book) }, cx));
    ui.until_translating();
    core.fail("rate_limit");
    ui.until_idle();
    assert!(ui.shows("translation-failed"));
    ui.wait_until("the library knows", |ui| ui.library()[0].status == RecentStatus::Error);
    ui.click("job-log");
    assert!(ui.shows("log-lines"));
    ui.press("escape");
    ui.click("retry");
    ui.until_translating();
    let runs = core.runs();
    // What was translated is not paid twice.
    assert!(runs[0].contains("--ignore-cache") && !runs[1].contains("--ignore-cache"));
    core.go();
    ui.until_idle();
    ui.wait_until("the translation is open", |ui| ui.read(|reader, _| reader.translation().is_some()));
}

#[gpui_kit::test]
fn a_missing_key_stops_the_job_before_the_core_runs(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::untranslated(cx);
    ui.state(|state, _| std::fs::write(state.backend().model_config_path().path, "").unwrap());
    ui.click("Hàng đợi");
    ui.queue(|queue, cx| queue.translate(order(&book), cx));
    ui.until_idle();
    ui.queue(|queue, _| {
        let failure = queue.jobs().all()[0].failure().unwrap();
        assert!(failure.message.contains("Chưa nhập API key"), "{}", failure.message);
    });
    assert!(ui.shows("job-settings") && core.runs().is_empty());
}

/// Ids made of text.
trait IntoId {
    fn into_id(self) -> gpui_kit::SharedString;
}

impl IntoId for String {
    fn into_id(self) -> gpui_kit::SharedString {
        self.into()
    }
}
