//! The window: which screen shows, the title bar, and the commands that work everywhere.

mod settings;
mod shortcuts;
mod sidebar;

use std::collections::BTreeSet;
use std::path::PathBuf;

use desktop_core::recents::RecentEntry;
use gpui_kit::component::{ActiveTheme as _, TitleBar, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Action, AnyWindowHandle, App, Context, Entity, ExternalPaths, FocusHandle, Focusable, PathPromptOptions, Subscription, Window, div, px};

use crate::actions::{About, OpenPdf, OpenSettings, Palette, ShowShortcuts};
use crate::reader::{Reader, ReaderEvent};
use crate::state::{AppEvent, AppState, CoreStatus, follow_system_theme};
use crate::toasts::{self, Message};
use sidebar::Room;

const LOGO: &str = "icons/book-open-text.svg";
pub const INSTALL_COMMAND: &str = "uv tool install --from /đường/dẫn/tới/twinlex twinlex";
/// The toast that says the core is missing, closed once it is found.
const CORE_SCOPE: &str = "core-missing";
/// The parts that light up while files are dragged over the window.
const DROP_GROUP: &str = "window";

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
}

pub struct Shell {
    screen: Screen,
    reader: Option<(Entity<Reader>, Subscription)>,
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
        on_command::<About>(cx, |_, window, cx| {
            window.open_alert_dialog(cx, |dialog, _, _| dialog.title(crate::APP_NAME).description(concat!("Phiên bản ", env!("CARGO_PKG_VERSION"))));
        });
        let subscriptions = vec![
            follow_system_theme(window),
            cx.subscribe_in(&state, window, Self::app_event),
            // Keys go to the focused element: when that one is gone, back to the window
            cx.on_focus_lost(window, |this, window, cx| this.take_focus(window, cx)),
        ];
        Self { screen: Screen::View(View::Library), reader: None, focus, window: window.window_handle(), _subscriptions: subscriptions }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn reader(&self) -> Option<&Entity<Reader>> {
        self.reader.as_ref().map(|(reader, _)| reader)
    }

    pub fn show(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.close_document(window, cx);
        self.screen = Screen::View(view);
        cx.notify();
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

    fn open_document(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Opening what is already open would lose the place.
        if self.reader().is_some_and(|reader| reader.read(cx).path() == path) {
            return;
        }
        self.close_document(window, cx);
        let reader = cx.new(|cx| {
            let mut reader = Reader::new(path, window, cx);
            reader.open(window, cx);
            reader
        });
        let events = cx.subscribe_in(&reader, window, |this, _, event, window, cx| match event {
            ReaderEvent::Close => this.show(View::Library, window, cx),
            ReaderEvent::Translate { page } => this.open_translate(*page, window, cx),
        });
        self.reader = Some((reader, events));
        self.screen = Screen::Reader;
        cx.notify();
    }

    /// The dialog that says what a translation takes before it starts.
    fn open_translate(&mut self, _page: Option<usize>, _: &mut Window, _: &mut Context<Self>) {}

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
            (1, Some(path)) => self.open_document(path, window, cx),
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
                (None, Room::Bar) => root.child(page).child(sidebar),
                (None, _) => root.child(h_flex().flex_1().min_h_0().items_stretch().child(sidebar).child(page.h_auto())),
            })
            .child(drop)
    }
}
