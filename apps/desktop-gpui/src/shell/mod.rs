//! The window: which screen shows, the title bar, and the commands that work everywhere.

mod settings;
mod shortcuts;
mod sidebar;

use std::path::PathBuf;

use gpui_kit::component::{ActiveTheme as _, TitleBar, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Action, AnyWindowHandle, App, Context, Entity, ExternalPaths, FocusHandle, Focusable, PathPromptOptions, Subscription, Window, div, px};

use crate::actions::{About, OpenPdf, OpenSettings, Palette, ShowShortcuts};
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
}

pub struct Shell {
    screen: Screen,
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
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
        ];
        Self { screen: Screen::View(View::Library), focus, window: window.window_handle(), _subscriptions: subscriptions }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn show(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.screen = screen;
        cx.notify();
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

    fn pick_pdf(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Mở PDF".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.open_paths(&paths, cx));
            }
        })
        .detach();
    }

    /// Files picked, dropped on the window or opened from the system.
    pub fn open_paths(&mut self, _paths: &[PathBuf], _: &mut Context<Self>) {}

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
        let sidebar = self.sidebar(room, cx).into_any_element();
        v_flex()
            .key_context(crate::actions::APP)
            .track_focus(&self.focus)
            .group(DROP_GROUP)
            .relative()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.open_paths(paths.paths(), cx)))
            .child(TitleBar::new().bg(background).border_color(gpui_kit::transparent_black()).h(px(38.0)))
            .map(|root| match room {
                Room::Bar => root.child(page).child(sidebar),
                _ => root.child(h_flex().flex_1().min_h_0().items_stretch().child(sidebar).child(page.h_auto())),
            })
            .child(drop)
    }
}
