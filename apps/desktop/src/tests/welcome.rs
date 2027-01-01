//! The Welcome screen, from choosing the AI to the translated page.

use gpui_kit::TestAppContext;

use super::Ui;
use super::core::Core;
use super::pdf::Page;
use crate::onboarding;
use crate::shell::{Screen, View};

impl<'a> Ui<'a> {
    /// The app as it opens the first time, with a core.
    fn first_time(cx: &'a mut TestAppContext) -> (Self, Core) {
        let mut ui = Ui::new(cx);
        let core = Core::new(ui.home.path());
        let program = core.program().to_str().unwrap().to_owned();
        ui.state(|state, cx| state.change_settings(cx, |s| s.core_path = Some(program)));
        assert!(ui.window(|_, cx| onboarding::is_needed(cx)));
        let shell = ui.shell.clone();
        ui.window(|window, cx| shell.update(cx, |shell, cx| shell.show_welcome(window, cx)));
        ui.frame();
        (ui, core)
    }

    fn screen(&mut self) -> Screen {
        self.shell.read_with(self.cx, |shell, _| shell.screen())
    }
}

#[gpui_kit::test]
fn a_key_leads_to_a_translated_page(cx: &mut TestAppContext) {
    let (mut ui, core) = Ui::first_time(cx);
    ui.click("welcome-keys");
    ui.choose("model-provider", "OpenAI");
    ui.click(("key", 0usize));
    ui.type_text("secret-of-the-test");
    ui.frame();
    ui.click("welcome-next");
    assert!(ui.shows("start-trial"));

    let sample = ui.state(|state, _| state.backend().sample_pdf()).unwrap();
    let sample = std::path::Path::new(&sample);
    // What the core will make of it.
    let made = ui.files.book("screen-time", &[Page::new(&[])], &[super::reader::translated_page()], &super::reader::paragraphs(), Some("1"));
    let folder = made.with_file_name("screen-time-vi");
    std::fs::rename(&folder, sample.with_file_name("screen-time-vi")).unwrap();
    core.makes(sample);

    ui.wait_until("the page is counted", |ui| {
        ui.click("start-trial");
        ui.shows("trial-runs")
    });
    ui.until_translating();
    core.go();
    ui.until_idle();
    assert!(core.runs()[0].contains("--pages 1"));
    ui.wait_until("the translated page is there", |ui| ui.shows("read-sample"));
    ui.click("read-sample");
    assert_eq!(ui.screen(), Screen::Reader);
    ui.settle();
    assert!(ui.read(|reader, _| reader.translation().is_some()));
    assert!(!ui.window(|_, cx| onboarding::is_needed(cx)));
}

#[gpui_kit::test]
fn it_can_be_left_and_opened_again(cx: &mut TestAppContext) {
    let (mut ui, _core) = Ui::first_time(cx);
    assert!(ui.shows("welcome") && !ui.shows("keep-model"));
    ui.click("leave-welcome");
    assert_eq!(ui.screen(), Screen::View(View::Library));
    ui.with_core();
    ui.window(crate::shell::open_settings);
    ui.frame();
    ui.click("Ứng dụng");
    ui.click("show-welcome");
    assert!(ui.shows("welcome"));
    ui.click("keep-model");
    assert!(ui.shows("start-trial"));
    ui.click("other-ai");
    assert!(ui.shows("keep-model"));
}

#[gpui_kit::test]
fn dropping_a_file_on_it_opens_the_file(cx: &mut TestAppContext) {
    let (mut ui, _core) = Ui::first_time(cx);
    let pdf = ui.files.pdf("own.pdf", &[super::reader::source_page()]);
    ui.open(&pdf);
    assert_eq!(ui.screen(), Screen::Reader);
    assert!(!ui.shows("welcome"));
}
