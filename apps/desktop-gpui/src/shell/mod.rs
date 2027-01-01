//! The window: which screen shows, the title bar, and the commands that work everywhere.

pub mod log;
mod settings;
pub use settings::{Tab as SettingsTab, open as open_settings, open_at as open_settings_at};
mod shortcuts;
mod sidebar;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use desktop_core::recents::RecentEntry;
use gpui_kit::FontWeight;
use gpui_kit::component::{ActiveTheme as _, TitleBar, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Action, AnyElement, AnyWindowHandle, App, Context, Entity, ExternalPaths, FocusHandle, Focusable, Hsla, PathPromptOptions, Pixels, Subscription, Window, div, px};

use crate::actions::{self, About, CheckForUpdates, OpenPdf, OpenSettings, ShowShortcuts, ShowWelcome};
use crate::library::Library;
use crate::library::model::Filter;
use crate::library::screen::{LibraryEvent, LibraryScreen};
use crate::notebook::{self, Notebook, NotebookEvent};
use crate::onboarding::{self, Welcome, WelcomeEvent};
use crate::palette::{self, PaletteEvent, commands};
use crate::queue::errors::explain;
use crate::queue::jobs::{Job, Kind, Phase};
use crate::queue::screen::{QueueScreen, QueueScreenEvent, cost, file_name};
use crate::queue::{Queue, QueueEvent};
use crate::reader::{Reader, ReaderEvent};
use crate::reader::opening::Translation;
use crate::stats::{StatsEvent, StatsScreen};
use crate::state::{AppEvent, AppState, CoreStatus, follow_system_theme};
use crate::theme::SERIF;
use crate::toasts::{self, Message};
use crate::translate::{Want, batch};
use crate::translate::dialog::{self, Target};
use crate::ui;
use crate::update::{self, News, Updates};
pub use sidebar::Room;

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
    /// The id of a paragraph, when there is no highlight.
    pub paragraph: Option<String>,
}

/// The name of a document in the library: its Vietnamese title, else the original one, else the name of the file.
pub fn library_title(entry: &RecentEntry) -> String {
    let title = [&entry.title_vi, &entry.title].into_iter().flatten().map(|title| title.trim()).find(|title| !title.is_empty());
    title.map_or_else(|| Path::new(&entry.pdf).file_name().unwrap_or_default().to_string_lossy().into_owned(), str::to_owned)
}

/// Beside the content of a screen of the sidebar.
pub fn page_margin(window: &Window) -> Pixels {
    px(match Room::of(window.viewport_size().width.into()) {
        Room::Full => 40.0,
        Room::Icons => 24.0,
        Room::Bar => 16.0,
    })
}

/// The top of a screen of the sidebar, in the width its content takes.
pub fn page_header(title: &'static str, window: &Window) -> gpui_kit::Div {
    let narrow = Room::of(window.viewport_size().width.into()) == Room::Bar;
    let margin = page_margin(window);
    let size = if narrow { 30.0 } else { 36.0 };
    let heading = div().font_family(SERIF).text_size(px(size)).line_height(px(size * 1.25)).font_weight(FontWeight::SEMIBOLD).child(title);
    let row = h_flex().flex_none().w_full().max_w(px(1200.0)).mx_auto().flex_wrap().justify_between().gap_x_4().gap_y_3();
    row.px(margin).pt(margin.min(px(32.0))).pb_6().child(heading)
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
    library: Option<(Entity<LibraryScreen>, Subscription)>,
    stats: Option<(Entity<StatsScreen>, Subscription)>,
    /// What was picked in the palette.
    picked: Option<Subscription>,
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
        on_command::<CheckForUpdates>(cx, |_, window, cx| update::dialog::check(window, cx));
        on_command::<ShowShortcuts>(cx, |_, window, cx| shortcuts::open(window, cx));
        on_command::<actions::Palette>(cx, Self::open_palette);
        on_command::<ShowWelcome>(cx, Self::show_welcome);
        on_command::<About>(cx, |_, window, cx| {
            window.open_dialog(cx, |dialog, _, cx| ui::dialog(dialog, crate::APP_NAME, concat!("Phiên bản ", env!("CARGO_PKG_VERSION")), cx).w(px(360.0)));
        });
        let subscriptions = vec![
            follow_system_theme(window),
            cx.subscribe_in(&state, window, Self::app_event),
            cx.observe(&Library::global(cx), |_, _, cx| cx.notify()),
            cx.observe(&Queue::global(cx), |_, _, cx| cx.notify()),
            cx.subscribe_in(&Queue::global(cx), window, |this, _, QueueEvent::Ended(job), window, cx| this.job_ended(job, window, cx)),
            cx.observe(&Updates::global(cx), |_, _, cx| cx.notify()),
            cx.subscribe_in(&Updates::global(cx), window, |this, _, news, window, cx| this.update_news(news, window, cx)),
            // Keys go to the focused element: when that one is gone, back to the window
            cx.on_focus_lost(window, |this, window, cx| this.take_focus(window, cx)),
        ];
        let mut this = Self {
            screen: Screen::View(View::Library),
            reader: None,
            library: None,
            stats: None,
            picked: None,
            notebook: None,
            queue: None,
            welcome: None,
            focus,
            window: window.window_handle(),
            _subscriptions: subscriptions,
        };
        this.show_library(Filter::All, window, cx);
        this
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
        Library::global(cx).update(cx, Library::read);
        if view == View::Library {
            self.show_library(Filter::All, window, cx);
        }
        if view == View::Stats {
            let stats = cx.new(StatsScreen::new);
            let events = cx.subscribe_in(&stats, window, |this, _, StatsEvent::PickPdf, window, cx| this.pick_pdf(window, cx));
            self.stats = Some((stats, events));
        }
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
                QueueScreenEvent::Library => this.show_documents(Filter::New, window, cx),
            });
            self.queue = Some((queue, events));
        }
        cx.notify();
    }

    fn show_library(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        let library = cx.new(|cx| LibraryScreen::new(filter, window, cx));
        let events = cx.subscribe_in(&library, window, |this, _, event, window, cx| match event {
            LibraryEvent::Open { pdf } => this.open_document(pdf, None, window, cx),
            LibraryEvent::Translate { pdf } => this.translate_from_library(pdf.clone(), window, cx),
            LibraryEvent::TranslateMany(docs) => batch::open(docs.clone(), window, cx),
            LibraryEvent::PickPdf => this.pick_pdf(window, cx),
        });
        self.library = Some((library, events));
    }

    fn show_documents(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        self.show(View::Library, window, cx);
        if let Some((library, _)) = &self.library {
            library.update(cx, |library, cx| library.show(filter, cx));
        }
    }

    #[cfg(test)]
    pub fn library(&self) -> Option<&Entity<LibraryScreen>> {
        self.library.as_ref().map(|(library, _)| library)
    }

    /// The Translate dialog for a document that is not open.
    fn translate_from_library(&mut self, pdf: String, window: &mut Window, cx: &mut Context<Self>) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let path = pdf.clone();
        let looking = state.read(cx).run(async move { backend.probe_translation(path).await });
        cx.spawn_in(window, async move |_, cx| {
            let found = looking.await;
            let _ = cx.update(|window, cx| {
                let translation = match found {
                    Ok(probe) => probe.as_ref().map(Translation::from),
                    Err(why) => return Message::error(why).title("Không đọc được bản dịch").show(window, cx),
                };
                let name = Library::global(cx).read(cx).get(&pdf).map_or_else(|| file_name(&pdf).to_string(), |view| library_title(&view.entry));
                // From the first page that is left; with chapters to choose from there is nothing to open to.
                dialog::open(Target { pdf, name, translation, want: Want::Rest }, window, cx);
            });
        })
        .detach();
    }

    /// Runs a command of the reader that is open.
    pub fn to_reader(&self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        self.take_focus(window, cx);
        window.dispatch_action(action.boxed_clone(), cx);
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
        if let Some((library, _)) = self.library.take() {
            library.update(cx, |library, cx| library.release(window, cx));
        }
        self.stats = None;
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
        Updates::global(cx).update(cx, |updates, _| updates.set_document(None));
        reader.update(cx, |reader, cx| reader.release(window, cx));
        // Their buttons work on a document that is no longer open.
        toasts::close_scope(&path, window, cx);
        AppState::global(cx).update(cx, |state, cx| state.write_page(cx));
        window.focus(&self.focus, cx);
    }

    fn open_document(&mut self, path: &str, goal: Option<Goal>, window: &mut Window, cx: &mut Context<Self>) {
        // Opening what is already open would lose the place.
        if let Some(reader) = self.reader().filter(|reader| reader.read(cx).path() == path).cloned() {
            if let Some(goal) = goal {
                reader.update(cx, |reader, cx| reader.go_to_goal(goal, cx));
            }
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
        Updates::global(cx).update(cx, |updates, _| updates.set_document(Some(path.into())));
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

    fn update_news(&mut self, news: &News, window: &mut Window, cx: &mut Context<Self>) {
        update::dialog::tell(news, window, cx);
        if let News::Updated { doc: Some(doc), .. } | News::Incomplete { doc: Some(doc), .. } = news
            && self.reader.is_none()
            && Path::new(doc).is_file()
        {
            self.open_document(doc, None, window, cx);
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

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.reader().map(|reader| reader.read(cx).translation().is_some());
        let palette = palette::open(commands::all(reading, cx), window, cx);
        self.picked = Some(cx.subscribe_in(&palette, window, |this, _, event, window, cx| match event {
            PaletteEvent::Open { pdf } => this.open_document(pdf, None, window, cx),
            PaletteEvent::Hit(hit) => {
                let goal = Goal { page: hit.page.saturating_sub(1) as usize, highlight: None, paragraph: Some(hit.paragraph_id.clone()) };
                this.open_document(&hit.pdf, Some(goal), window, cx);
            }
            PaletteEvent::Run(run) => run(this, window, cx),
        }));
    }
}

/// Where the system draws the buttons of the window over its left corner, they lie on the column of the sidebar and the screen beside it takes the
/// whole height.
const TITLE_ABOVE_COLUMN: bool = cfg!(target_os = "macos");

fn title_bar(background: Hsla) -> TitleBar {
    TitleBar::new().bg(background).border_color(gpui_kit::transparent_black()).h(px(38.0))
}

fn column(sidebar: AnyElement, background: Hsla) -> impl IntoElement {
    let title = TITLE_ABOVE_COLUMN.then(|| title_bar(background));
    v_flex().flex_none().h_full().children(title).child(div().flex_1().min_h_0().child(sidebar))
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
            .children(self.library.as_ref().map(|(library, _)| library.clone()))
            .children(self.stats.as_ref().map(|(stats, _)| stats.clone()))
            .children(self.queue.as_ref().map(|(queue, _)| queue.clone()))
            .when(room != Room::Bar, |page| page.mb_2().mr_2().rounded(theme.radius_lg).shadow(ui::sheet(cx)).when(TITLE_ABOVE_COLUMN, |page| page.mt_2()));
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
            .text_size(px(14.0))
            .text_color(foreground)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.open_paths(paths.paths(), window, cx)))
            .when(reader.is_none() && (!TITLE_ABOVE_COLUMN || (room == Room::Bar && welcome.is_none())), |root| root.child(title_bar(background)))
            .map(|root| match (reader, room) {
                (Some(reader), _) => root.child(reader),
                (None, _) if welcome.is_some() => {
                    let title = TITLE_ABOVE_COLUMN.then(|| div().absolute().top_0().left_0().right_0().child(title_bar(gpui_kit::transparent_black())));
                    root.child(div().relative().flex_1().min_h_0().children(welcome).children(title))
                }
                (None, Room::Bar) => root.child(page).child(sidebar),
                (None, _) => root.child(h_flex().flex_1().min_h_0().items_stretch().child(column(sidebar, background)).child(page.h_auto())),
            })
            .child(drop)
    }
}
