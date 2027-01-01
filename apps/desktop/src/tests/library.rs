//! The library: what it says about documents, how it sorts and filters them, and what can be done with them.

use std::time::Instant;

use desktop_core::recents::{RecentEntry, RecentStatus, RecentView};
use desktop_core::settings::LibrarySort;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, TestAppContext};

use super::Ui;
use super::jobs::order;
use super::reader::source_page;
use crate::library::model::{DocView, Filter, Status, fold, reading_now, sort};
use crate::library::screen::Shelves;
use crate::library::Library;
use crate::queue::jobs::Jobs;
use crate::shell::{Screen, View};
use crate::ui::SLOW_READ;

pub fn recent(pdf: &str, change: impl FnOnce(&mut RecentView)) -> RecentView {
    let entry = RecentEntry {
        added_at: None,
        date: "2026-11-20".into(),
        last_page: None,
        last_read_at: None,
        model: None,
        opened_at: "2026-11-20T10:00:00+07:00".into(),
        out_dir: pdf.replace(".pdf", "-vi"),
        pages: None,
        pdf: pdf.into(),
        status: RecentStatus::Ok,
        title: None,
        title_vi: None,
        total_pages: Some(16),
    };
    let mut view = RecentView { entry, pdf_exists: true, outputs_exist: true };
    change(&mut view);
    view
}

fn doc(pdf: &str, change: impl FnOnce(&mut RecentView)) -> DocView {
    DocView::new(&recent(pdf, change), &Jobs::default())
}

fn new(view: &mut RecentView) {
    (view.entry.status, view.outputs_exist) = (RecentStatus::New, false);
}

#[test]
fn what_is_said_about_a_document() {
    let mut jobs = Jobs::default();
    jobs.translate("run".into(), order("/a/dang.pdf"));
    jobs.translate("wait".into(), order("/a/cho.pdf"));
    jobs.starting("run", Instant::now());
    let cases = [
        (recent("/a/xong.pdf", |_| {}), Status::Done, "Đã dịch"),
        (recent("/a/mot-phan.pdf", |v| (v.entry.pages, v.entry.total_pages) = (Some("1-12".into()), Some(40))), Status::Partial("1–12".into()), "Đã dịch trang 1–12"),
        (recent("/a/het.pdf", |v| v.entry.pages = Some("1-16".into())), Status::Done, "Đã dịch"),
        (recent("/a/moi.pdf", new), Status::New, "Chưa dịch"),
        (recent("/a/cho.pdf", new), Status::Waiting, "Đang chờ dịch"),
        (recent("/a/dang.pdf", new), Status::Running, "Đang dịch"),
        (recent("/a/loi.pdf", |v| v.entry.status = RecentStatus::Error), Status::Error, "Lỗi"),
        (recent("/a/cu.pdf", |v| v.entry.status = RecentStatus::NeedsRetranslate), Status::NeedsRetranslate, "Cần dịch lại"),
        (recent("/a/mat.pdf", |v| v.pdf_exists = false), Status::MissingPdf, "Không thấy file gốc"),
        (recent("/a/thieu.pdf", |v| v.outputs_exist = false), Status::MissingOutputs, "Thiếu file kết quả"),
    ];
    let mut docs = Vec::new();
    for (view, status, label) in cases {
        let doc = DocView::new(&view, &jobs);
        assert_eq!((&doc.status, doc.status.label().as_str()), (&status, label), "{}", doc.entry.pdf);
        docs.push(doc);
    }
    docs.push(doc("/a/doc-do.pdf", |v| v.entry.last_page = Some(5)));
    docs.push(doc("/a/doc-het.pdf", |v| v.entry.last_page = Some(16)));
    let pick = |filter| docs.iter().filter(|doc| doc.matches(filter)).map(|doc| doc.entry.pdf.trim_start_matches("/a/").trim_end_matches(".pdf")).collect::<Vec<_>>();
    assert_eq!(pick(Filter::All).len(), 12);
    assert_eq!(pick(Filter::Reading), ["doc-do"]);
    assert_eq!(pick(Filter::Translated), ["xong", "mot-phan", "het", "doc-do", "doc-het"]);
    assert_eq!(pick(Filter::New), ["moi", "cho", "dang"]);
    assert_eq!(pick(Filter::Issue), ["loi", "cu", "mat", "thieu"]);
}

#[test]
fn a_first_translation_that_failed_is_an_error() {
    let mut jobs = Jobs::default();
    jobs.translate("e".into(), order("/a/moi.pdf"));
    jobs.starting("e", Instant::now());
    jobs.start_failed("e", "x".into());
    assert_eq!(DocView::new(&recent("/a/moi.pdf", new), &jobs).status, Status::Error);
}

#[test]
fn documents_are_found_by_name_or_author_without_accents() {
    let paper = doc("/a/paper.pdf", |v| (v.entry.title, v.entry.title_vi) = (Some("Attention Is All You Need".into()), Some("Chỉ cần cơ chế chú ý".into())));
    assert_eq!(paper.title, "Chỉ cần cơ chế chú ý");
    for query in ["CHU Y", "attention need", "paper", "  "] {
        assert!(paper.found_by(query, None), "{query}");
    }
    assert!(!paper.found_by("vaswani", None));
    assert!(paper.found_by("vaswani", Some("Ashish Vaswani, Noam Shazeer")));
    assert!(doc("/a/Đường đi.pdf", |_| {}).found_by("duong", None));
    assert_eq!(fold("Ho\u{300}a"), fold("HÒA"));
}

#[test]
fn the_shelf_keeps_the_chosen_order() {
    let at = |pdf: &str, opened: &str, added: Option<&str>| doc(pdf, |v| (v.entry.opened_at, v.entry.added_at) = (opened.into(), added.map(Into::into)));
    let docs = [
        at("/a/Ông.pdf", "2026-11-20T10:00:00+07:00", Some("2026-11-22T10:00:00+07:00")),
        at("/a/an.pdf", "2026-11-23T10:00:00+07:00", Some("2026-11-21T10:00:00+07:00")),
        at("/a/Zeta.pdf", "2026-11-10T10:00:00+07:00", None),
        at("/a/hong.pdf", "hỏng", None),
    ];
    let sorted = |by| {
        let mut docs = docs.to_vec();
        sort(&mut docs, by);
        docs.into_iter().map(|doc| doc.title).collect::<Vec<_>>()
    };
    assert_eq!(sorted(LibrarySort::Read), ["an.pdf", "Ông.pdf", "Zeta.pdf", "hong.pdf"]);
    assert_eq!(sorted(LibrarySort::Added), ["Ông.pdf", "an.pdf", "Zeta.pdf", "hong.pdf"]);
    assert_eq!(sorted(LibrarySort::Name), ["an.pdf", "hong.pdf", "Ông.pdf", "Zeta.pdf"]);
}

#[test]
fn reading_goes_on_with_what_was_read_last_and_is_not_finished() {
    let read = |pdf: &str, page, at: &str| doc(pdf, |v| (v.entry.last_page, v.entry.last_read_at) = (Some(page), Some(at.into())));
    let mut docs = vec![
        read("/a/1.pdf", 2, "2026-11-20T10:00:00+07:00"),
        read("/a/2.pdf", 3, "2026-11-23T10:00:00+07:00"),
        read("/a/het.pdf", 16, "2026-11-24T10:00:00+07:00"),
        read("/a/mat.pdf", 2, "2026-11-24T11:00:00+07:00"),
        doc("/a/chua-doc.pdf", |_| {}),
    ];
    docs[3].pdf_exists = false;
    assert_eq!(reading_now(&docs).unwrap().title, "2.pdf");
    assert!(reading_now(&docs[2..]).is_none());
}

#[test]
fn shelves_fill_the_width() {
    for width in [420.0, 700.0, 800.0, 1100.0, 1400.0, 2600.0] {
        let shelves = Shelves::of(width);
        assert!(shelves.book >= 132.0 && shelves.book < 400.0, "{width}: {shelves:?}");
    }
    assert!(Shelves::of(1400.0).columns > Shelves::of(900.0).columns);
}

impl Ui<'_> {
    /// Files that are in the library, in this order from the one added last.
    fn shelf(&mut self, names: &[&str]) -> Vec<std::path::PathBuf> {
        let paths: Vec<_> = names.iter().map(|name| self.files.pdf(name, &[source_page(), source_page()])).collect();
        for path in paths.iter().rev() {
            self.open(path);
            self.wait_until("it is in the library", |ui| ui.library().iter().any(|entry| entry.pdf == path.to_str().unwrap()));
        }
        self.click("close-document");
        self.wait_until("the library is read", |ui| ui.titles().len() == names.len());
        paths
    }

    /// Files that were added without being opened.
    fn unread(&mut self, names: &[&str]) {
        let paths: Vec<_> = names.iter().map(|name| self.files.pdf(name, &[source_page()])).collect();
        self.open_all(&paths);
        self.wait_until("the library is read", |ui| ui.titles().len() == names.len());
        self.choose_in("library-sort", "Tên A–Z");
    }

    fn titles(&mut self) -> Vec<String> {
        self.shell.read_with(self.cx, |shell, cx| shell.library().map(|library| library.read(cx).titles()).unwrap_or_default())
    }

    fn choose_in(&mut self, menu: impl Into<gpui_kit::ElementId>, label: &str) {
        self.click(menu);
        self.press_label(label);
    }

    /// Clicks what a screen reader finds by this name.
    pub fn press_label(&mut self, label: &str) {
        self.window(|window, cx| {
            let position = window.find_by_label(label).bounds().center();
            let (button, modifiers) = (MouseButton::Left, Modifiers::default());
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), cx);
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }), cx);
        });
        self.cx.run_until_parked();
        self.frame();
    }
}

#[gpui_kit::test]
fn an_empty_library_says_how_to_fill_it(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    assert!(ui.shows("library-empty") && ui.shows("library-open"));
}

#[gpui_kit::test]
fn a_folder_that_does_not_answer_is_said(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.window(|_, cx| Library::global(cx).update(cx, |library, cx| library.forget(cx)));
    ui.frame();
    assert!(!ui.shows("library-empty") && !ui.shows("library-slow"));
    ui.cx.executor().advance_clock(SLOW_READ);
    ui.frame();
    assert!(ui.shows("library-slow"));
    ui.window(|_, cx| Library::global(cx).update(cx, Library::read));
    ui.wait_until("it is read", |ui| ui.shows("library-empty"));
    assert!(!ui.shows("library-slow"));
}

#[gpui_kit::test]
fn a_book_opens_from_the_shelf_and_the_shelf_keeps_its_order(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.shelf(&["mot.pdf", "hai.pdf", "ba.pdf"]);
    assert_eq!(ui.titles(), ["mot.pdf", "hai.pdf", "ba.pdf"]);
    ui.choose_in("library-sort", "Tên A–Z");
    assert_eq!(ui.titles(), ["ba.pdf", "hai.pdf", "mot.pdf"]);
    let saved = desktop_core::settings::SettingsFile::load(ui.home.path());
    assert_eq!(saved.get().library_sort, LibrarySort::Name);
    ui.click(("book", 1usize));
    ui.wait_until("it is open", |ui| ui.shell.read_with(ui.cx, |shell, _| shell.reader().is_some()));
    assert!(ui.read(|reader, _| reader.path().ends_with("hai.pdf")));
}

#[gpui_kit::test]
fn the_shelf_filters_and_searches(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.shelf(&["Đường đi.pdf", "hai.pdf"]);
    ui.click("library-search");
    ui.window(|window, cx| window.input("duong", cx));
    ui.frame();
    assert_eq!(ui.titles(), ["Đường đi.pdf"]);
    ui.window(|window, cx| window.input("xyz", cx));
    ui.frame();
    assert!(ui.titles().is_empty() && ui.shows("library-no-match"));
    ui.click("show-all");
    assert_eq!(ui.titles().len(), 2);
    ui.click("Có bản dịch");
    assert!(ui.titles().is_empty());
    ui.click("Chưa dịch");
    assert_eq!(ui.titles().len(), 2);
}

#[gpui_kit::test]
fn a_book_taken_off_the_shelf_can_be_put_back(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.unread(&["mot.pdf", "hai.pdf"]);
    let file = ui.home.path().join("recents.json");
    let older = std::fs::read_to_string(&file).unwrap().replace("\"added_at\": \"20", "\"added_at\": \"19");
    std::fs::write(&file, older).unwrap();
    ui.click("Thư viện");
    let before = ui.library();
    assert!(before[0].added_at.as_ref().unwrap().starts_with("19"));
    ui.choose_in(("book-actions", 0usize), "Bỏ khỏi thư viện");
    ui.wait_until("it is gone", |ui| ui.titles() == ["mot.pdf"]);
    ui.click("toast-action");
    ui.wait_until("it is back", |ui| ui.titles().len() == 2);
    for entry in before {
        assert!(ui.library().contains(&entry), "{entry:?} {:?}", ui.library());
    }
}

#[gpui_kit::test]
fn the_document_being_read_is_at_the_top(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    ui.update(|reader, _, cx| reader.go_to_page(4, cx));
    ui.click("close-document");
    ui.wait_until("the library is read", |ui| ui.shows("reading-now"));
    ui.wait_until("the page is there", |ui| ui.window(|window, _| window.try_find_by_label("Đọc tiếp Một bài báo, trang 5").is_some()));
    ui.click("read-on");
    ui.settle();
    assert_eq!(ui.page(), 4);
}

/// Whether the app still has the file open.
#[cfg(unix)]
fn is_open_here(file: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let wanted = std::fs::metadata(file).unwrap();
    let open = std::fs::read_dir("/dev/fd").unwrap().flatten().filter_map(|fd| fd.file_name().to_str()?.parse().ok());
    // SAFETY: only asks about the descriptor; one closed in between answers with an error.
    open.filter_map(|fd| rustix::fs::fstat(unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) }).ok())
        .any(|found| i128::from(found.st_dev) == i128::from(wanted.dev()) && found.st_ino == wanted.ino())
}

#[gpui_kit::test]
fn a_moved_original_is_found_again(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.book(None);
    ui.open(&book);
    ui.settle();
    ui.click("close-document");
    ui.frame();
    // Work in the background may take a moment to let go of it.
    #[cfg(unix)]
    ui.wait_until("the app lets go of the file, or Windows would not let it be moved", |_| !is_open_here(&book));
    let moved = book.with_file_name("moved.pdf");
    ui.wait_until("the file can be moved", |_| std::fs::rename(&book, &moved).is_ok());
    ui.click("Thư viện");
    ui.wait_until("it is missed", |ui| ui.shows("issues"));
    ui.click("issues");
    assert_eq!(ui.titles().len(), 1);
    let (from, to) = (book.to_str().unwrap().to_owned(), moved.to_str().unwrap().to_owned());
    let library = ui.shell.read_with(ui.cx, |shell, _| shell.library().cloned()).unwrap();
    ui.window(|window, cx| library.update(cx, |library, cx| library.relink(from, to.clone(), false, window, cx)));
    ui.frame();
    assert!(ui.window(|window, cx| window.has_active_dialog(cx)), "không có bản dịch cạnh file mới thì hỏi");
    assert_ne!(ui.library()[0].pdf, to);
    ui.press_label("Thêm như bài chưa dịch");
    ui.wait_until("it points there", |ui| ui.library()[0].pdf == to);
    assert_eq!(ui.library()[0].status, RecentStatus::New);
}

#[gpui_kit::test]
fn several_books_are_translated_together(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.unread(&["mot.pdf", "hai.pdf"]);
    ui.window(|window, cx| window.hover(("book", 0usize), cx));
    ui.frame();
    ui.click(("pick-book", 0usize));
    ui.click(("pick-book", 1usize));
    assert!(ui.shows("picked"));
    ui.click("translate-picked");
    assert!(ui.window(|window, cx| window.has_active_dialog(cx)));
    ui.press("escape");
    ui.click("unpick");
    assert!(!ui.shows("picked"));
    ui.choose_in(("book-actions", 0usize), "Dịch…");
    assert!(ui.window(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(ui.shell.read_with(ui.cx, |shell, _| shell.screen()), Screen::View(View::Library));
}
