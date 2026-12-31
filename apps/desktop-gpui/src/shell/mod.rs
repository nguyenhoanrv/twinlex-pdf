//! The window: which screen shows, the title bar, and the commands that work everywhere.

pub mod log;
mod settings;
pub use settings::open as open_settings;
mod shortcuts;
mod sidebar;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use desktop_core::recents::RecentEntry;
use gpui_kit::FontWeight;
use gpui_kit::component::{ActiveTheme as _, TitleBar, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Action, AnyWindowHandle, App, Context, Entity, ExternalPaths, FocusHandle, Focusable, PathPromptOptions, Subscription, Window, div, px};

use crate::actions::{About, OpenPdf, OpenSettings, Palette, ShowShortcuts, ShowWelcome};
use crate::notebook::{self, Notebook, NotebookEvent};
use crate::onboarding::{self, Welcome, WelcomeEvent};
use crate::queue::errors::explain;
use crate::queue::jobs::{Job, Kind, Phase};
use crate::queue::screen::{QueueScreen, QueueScreenEvent, cost, file_name};
use crate::queue::{Queue, QueueEvent};
use crate::reader::{Reader, ReaderEvent};
use crate::state::{AppEvent, AppState, CoreStatus, follow_system_theme};
use crate::theme::SERIF;
use crate::toasts::{self, Message};
use crate::translate::Want;
use crate::translate::dialog::{self, Target};
use sidebar::Room;

pub const LOGO: &str = "icons/book-open-text.svg";
pub const INSTALL_COMMAND: &str = "uv tool install --from /đường/dẫn/tới/twinlex twinlex";
/// The toast that says the core is missing, closed once it is found.
const CORE_SCOPE: &str = "core-missing";
/// The parts that light up while files are dragged over the window.
const DROP_GROUP: &str = "window";

/// Where to go in a document that opens.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    /// From 0.
    pub page: usize,
    /// The id of a highlight.
    pub highlight: Option<String>,
}

/// The name of a document in the library: its Vietnamese title, else the original one, else the name of the file.
pub fn library_title(entry: &RecentEntry) -> String {
    let title = [&entry.title_vi, &entry.title].into_iter().flatten().map(|title| title.trim()).find(|title| !title.is_empty());
    title.map_or_else(|| Path::new(&entry.pdf).file_name().unwrap_or_default().to_string_lossy().into_owned(), str::to_owned)
}

/// The top of a screen of the sidebar, in the width its content takes.
pub fn page_header(title: &'static str) -> gpui_kit::Div {
    let heading = div().font_family(SERIF).text_size(px(28.0)).font_weight(FontWeight::SEMIBOLD).child(title);
    v_flex().flex_none().w_full().max_w(px(1200.0)).mx_auto().px(px(40.0)).pt(px(32.0)).pb_3().gap_4().child(heading)
}

/// A screen of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Library,
    Notebook,
    Queue,
    Stats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    View(View),
    Reader,
    Welcome,
}

pub struct Shell {
    screen: Screen,
    reader: Option<(Entity<Reader>, Subscription)>,
    notebook: Option<(Entity<Notebook>, Subscription)>,
    queue: Option<(Entity<QueueScreen>, Subscription)>,
    welcome: Option<(Entity<Welcome>, Subscription)>,
    focus: FocusHandle,
    window: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Runs a command from the keyboard or the menu, unless a dialog is open.
fn on_command<A: Action>(cx: &mut Context<Shell>, run: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + Copy + 'static) {
    let this = cx.weak_entity();
    let app: &mut App = cx;
    app.on_action(move |_: &A, cx| {
        let this = this.clone();
        cx.defer(move |cx| {
            let Some(shell) = this.upgrade() else { return };
            let window = shell.read(cx).window;
            let _ = window.update(cx, |_, window, cx| {
                if !window.has_active_dialog(cx) {
                    shell.update(cx, |shell, cx| run(shell, window, cx));
                }
            });
        });
    });
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        on_command::<OpenPdf>(cx, Self::pick_pdf);
        on_command::<OpenSettings>(cx, |_, window, cx| settings::open(window, cx));
        on_command::<ShowShortcuts>(cx, |_, window, cx| shortcuts::open(window, cx));
        on_command::<Palette>(cx, Self::open_palette);
        on_command::<ShowWelcome>(cx, Self::show_welcome);
        on_command::<About>(cx, |_, window, cx| {
            window.open_alert_dialog(cx, |dialog, _, _| dialog.title(crate::APP_NAME).description(concat!("Phiên bản ", env!("CARGO_PKG_VERSION"))));
        });
        let subscriptions = vec![
            follow_system_theme(window),
            cx.subscribe_in(&state, window, Self::app_event),
            cx.subscribe_in(&Queue::global(cx), window, |this, _, QueueEvent::Ended(job), window, cx| this.job_ended(job, window, cx)),
            // Keys go to the focused element: when that one is gone, back to the window
            cx.on_focus_lost(window, |this, window, cx| this.take_focus(window, cx)),
        ];
        Self { screen: Screen::View(View::Library), reader: None, notebook: None, queue: None, welcome: None, focus, window: window.window_handle(), _subscriptions: subscriptions }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn reader(&self) -> Option<&Entity<Reader>> {
        self.reader.as_ref().map(|(reader, _)| reader)
    }

    pub fn show(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.close_document(window, cx);
        self.close_view(window, cx);
        self.screen = Screen::View(view);
        if view == View::Notebook {
            let notebook = cx.new(Notebook::new);
            let events = cx.subscribe_in(&notebook, window, |this, _, event, window, cx| match event {
                NotebookEvent::Open { pdf, goal } => this.open_document(pdf, Some(goal.clone()), window, cx),
                NotebookEvent::Library => this.show(View::Library, window, cx),
            });
            self.notebook = Some((notebook, events));
        }
        if view == View::Queue {
            let queue = cx.new(QueueScreen::new);
            let events = cx.subscribe_in(&queue, window, |this, _, event, window, cx| match event {
                QueueScreenEvent::Open { pdf } => this.open_document(pdf, None, window, cx),
                QueueScreenEvent::Library => this.show(View::Library, window, cx),
            });
            self.queue = Some((queue, events));
        }
        cx.notify();
    }

    /// Shows the Welcome screen.
    pub fn show_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_document(window, cx);
        self.close_view(window, cx);
        self.screen = Screen::Welcome;
        let welcome = cx.new(|cx| Welcome::new(window, cx));
        let events = cx.subscribe_in(&welcome, window, |this, _, event, window, cx| match event {
            WelcomeEvent::Open { pdf } => this.open_document(pdf, None, window, cx),
            WelcomeEvent::PickPdf => this.pick_pdf(window, cx),
            WelcomeEvent::Leave => {
                this.show(View::Library, window, cx);
                if let Some(text) = onboarding::farewell(cx) {
                    Message::new(text).show(window, cx);
                }
            }
        });
        self.welcome = Some((welcome, events));
        cx.notify();
    }

    fn close_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((notebook, _)) = self.notebook.take() {
            notebook::release(&notebook, window, cx);
        }
        if let Some((queue, _)) = self.queue.take() {
            queue.update(cx, |queue, cx| queue.release(window, cx));
        }
        if let Some((welcome, _)) = self.welcome.take() {
            welcome.update(cx, |welcome, cx| welcome.release(window, cx));
        }
    }

    fn take_focus(&self, window: &mut Window, cx: &mut App) {
        let focus = self.reader().map_or_else(|| self.focus.clone(), |reader| reader.read(cx).focus_handle(cx));
        window.focus(&focus, cx);
    }

    fn close_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((reader, _)) = self.reader.take() else { return };
        let path = reader.read(cx).path().to_owned();
        reader.update(cx, |reader, cx| reader.release(window, cx));
        // Their buttons work on a document that is no longer open.
        toasts::close_scope(&path, window, cx);
        AppState::global(cx).update(cx, |state, cx| state.write_page(cx));
        window.focus(&self.focus, cx);
    }

    fn open_document(&mut self, path: &str, goal: Option<Goal>, window: &mut Window, cx: &mut Context<Self>) {
        // Opening what is already open would lose the place.
        if self.reader().is_some_and(|reader| reader.read(cx).path() == path) {
            return;
        }
        self.close_document(window, cx);
        self.close_view(window, cx);
        let reader = cx.new(|cx| {
            let mut reader = Reader::new(path, window, cx);
            reader.open(goal, window, cx);
            reader
        });
        let events = cx.subscribe_in(&reader, window, |this, _, event, window, cx| match event {
            ReaderEvent::Close => this.show(View::Library, window, cx),
            ReaderEvent::Translate(want) => this.open_translate(*want, window, cx),
        });
        self.reader = Some((reader, events));
        self.screen = Screen::Reader;
        cx.notify();
    }

    /// Tells about a job that ended, in the system too when the window is not in front, and shows the new translation when its document is open.
    fn job_ended(&mut self, job: &Job, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((welcome, _)) = self.welcome.as_ref().filter(|(welcome, _)| welcome.read(cx).shows(&job.order.pdf)) {
            welcome.clone().update(cx, |welcome, cx| welcome.translated(window, cx));
            return;
        }
        let reader = self.reader().filter(|reader| reader.read(cx).path() == job.order.pdf).cloned();
        let title = reader.as_ref().map_or_else(|| file_name(&job.order.pdf), |reader| reader.read(cx).name().into());
        let outside = AppState::global(cx).read(cx).settings().notify && !window.is_window_active();
        match &job.phase {
            Phase::Done(_) => {
                let done = match job.kind {
                    Kind::Translate => "Đã dịch xong",
                    Kind::Rebuild => "Đã dựng lại xong",
                    Kind::Append => "Đã dịch thêm xong",
                };
                let message = Message::new(title).title(format!("{done} · {}", cost(job))).also_in_system(outside);
                match reader {
                    Some(reader) => {
                        reader.update(cx, |reader, cx| reader.look_for_translation(cx));
                        message.show(window, cx);
                    }
                    None => {
                        let (this, pdf) = (cx.weak_entity(), job.order.pdf.clone());
                        let open = move |window: &mut Window, cx: &mut App| {
                            let _ = this.update(cx, |this, cx| this.open_document(&pdf, None, window, cx));
                        };
                        message.action("Mở", open).show(window, cx);
                    }
                }
            }
            // The reader says it in place of the translation.
            _ if reader.is_some_and(|reader| reader.read(cx).translation().is_none()) => {}
            Phase::Failed(_) => {
                let why = explain(job);
                Message::error(format!("{}. {}", why.title, why.hint)).title(format!("Dịch “{title}” không thành công")).also_in_system(outside).show(window, cx);
            }
            _ => Message::new(explain(job).hint).title(format!("Đã dừng dịch “{title}”")).show(window, cx),
        }
    }

    /// The dialog that says what a translation takes before it starts.
    pub fn open_translate(&mut self, want: Want, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.reader().map(|reader| reader.read(cx)) else { return };
        let target = Target { pdf: reader.path().into(), name: reader.name(), translation: reader.translation().cloned(), want };
        dialog::open(target, window, cx);
    }

    fn app_event(&mut self, state: &Entity<AppState>, event: &AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            AppEvent::Failed(why) => Message::error(why.clone()).show(window, cx),
            AppEvent::CoreChecked => {
                toasts::close_scope(CORE_SCOPE, window, cx);
                if let CoreStatus::Missing(why) = state.read(cx).core() {
                    let text = format!("Bạn vẫn đọc được PDF, nhưng chưa dịch được. Cài lõi bằng lệnh {INSTALL_COMMAND}, hoặc chọn lõi trong Cài đặt. Chi tiết: {why}");
                    Message::error(text).title("Chưa tìm thấy lõi dịch twinlex").scope(CORE_SCOPE).action("Mở Cài đặt", settings::open).show(window, cx);
                }
            }
        }
    }

    fn pick_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Mở PDF".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update_in(cx, |this, window, cx| this.open_paths(&paths, window, cx));
            }
        })
        .detach();
    }

    /// Files picked, dropped on the window or opened from the system: one opens, several only go into the library.
    pub fn open_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let is_pdf = |path: &&PathBuf| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let pdfs: BTreeSet<String> = paths.iter().filter(is_pdf).filter_map(|path| path.to_str()).map(str::to_owned).collect();
        match (pdfs.len(), pdfs.first()) {
            (0, _) if paths.is_empty() => {}
            (1, Some(path)) => self.open_document(path, None, window, cx),
            (0, _) => Message::error("Chỉ mở được file PDF. Hãy chọn hoặc thả file có đuôi .pdf.").show(window, cx),
            _ => self.add_to_library(pdfs, window, cx),
        }
    }

    fn add_to_library(&mut self, pdfs: BTreeSet<String>, window: &mut Window, cx: &mut Context<Self>) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let count = pdfs.len();
        let adding = state.read(cx).run(async move {
            let known = backend.list_recents().await?;
            for pdf in pdfs {
                let entry = known.iter().find(|view| view.entry.pdf == pdf).map(|view| view.entry.clone());
                let entry = match backend.probe_translation(pdf.clone()).await? {
                    Some(probe) => RecentEntry::translated(&pdf, &probe.result),
                    None => RecentEntry::untranslated(&pdf, entry),
                };
                if let Some(entry) = entry {
                    backend.add_recent(entry).await?;
                }
            }
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let added = adding.await;
            let _ = this.update_in(cx, |this, window, cx| match added {
                Ok(()) => {
                    this.show(View::Library, window, cx);
                    Message::new(format!("Đã thêm {count} tài liệu vào Thư viện")).show(window, cx);
                }
                Err(why) => Message::error(why).title("Không thêm được vào Thư viện").show(window, cx),
            });
        })
        .detach();
    }

    fn open_palette(&mut self, _: &mut Window, _: &mut Context<Self>) {}
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = Room::of(window.viewport_size().width.into());
        let theme = cx.theme();
        let page = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(theme.background)
            .children(self.notebook.as_ref().map(|(notebook, _)| notebook.clone()))
            .children(self.queue.as_ref().map(|(queue, _)| queue.clone()))
            .when(room != Room::Bar, |page| page.mb_2().mr_2().rounded(theme.radius_lg).border_1().border_color(theme.border));
        let drop = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .border_2()
            .border_dashed()
            .border_color(theme.primary)
            .bg(theme.background.opacity(0.85))
            .text_lg()
            .child("Thả PDF để thêm vào Thư viện")
            .invisible()
            .group_drag_over::<ExternalPaths>(DROP_GROUP, |style| style.visible());
        let (background, foreground) = (theme.sidebar, theme.foreground);
        let reader = self.reader().cloned();
        let welcome = self.welcome.as_ref().map(|(welcome, _)| welcome.clone());
        let sidebar = self.sidebar(room, cx).into_any_element();
        v_flex()
            .key_context(crate::actions::APP)
            .track_focus(&self.focus)
            .group(DROP_GROUP)
            .relative()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.open_paths(paths.paths(), window, cx)))
            .when(reader.is_none(), |root| root.child(TitleBar::new().bg(background).border_color(gpui_kit::transparent_black()).h(px(38.0))))
            .map(|root| match (reader, room) {
                (Some(reader), _) => root.child(reader),
                (None, _) if welcome.is_some() => root.child(div().flex_1().min_h_0().children(welcome)),
                (None, Room::Bar) => root.child(page).child(sidebar),
                (None, _) => root.child(h_flex().flex_1().min_h_0().items_stretch().child(sidebar).child(page.h_auto())),
            })
            .child(drop)
    }
}
