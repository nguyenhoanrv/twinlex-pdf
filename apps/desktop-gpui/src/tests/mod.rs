mod shell;
mod toasts;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use desktop_core::AppDirs;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, App, Bounds, Context, Entity, TestAppContext, Window, WindowBounds, WindowOptions, px, size};
use tempfile::TempDir;

use crate::shell::Shell;
use crate::state::AppState;
use crate::{actions, theme};

/// The whole app in a headless window, with its files in a directory of its own.
struct Ui<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    home: TempDir,
}

fn dirs(home: &Path) -> AppDirs {
    AppDirs { data: home.into(), local_data: home.join("local"), config: home.join("config") }
}

impl<'a> Ui<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        Self::sized(cx, 1400.0)
    }

    fn sized(cx: &'a mut TestAppContext, width: f32) -> Self {
        let home = tempfile::tempdir().unwrap();
        let opened = Rc::new(RefCell::new(None));
        let _opening = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx).unwrap();
            AppState::init(dirs(home.path()), cx).unwrap();
            actions::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Default::default(), size: size(px(width), px(900.0)) })),
                ..TitleBar::window_options()
            };
            let opened = opened.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                let shell = cx.new(|cx| Shell::new(window, cx));
                *opened.borrow_mut() = Some(shell.clone());
                shell
            })
        });
        cx.run_until_parked();
        let window = cx.windows()[0];
        let shell = opened.borrow_mut().take().unwrap();
        let mut ui = Self { cx, window, shell, home };
        ui.frame();
        ui
    }

    fn window<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx.update_window(self.window, |_, window, cx| f(window, cx)).unwrap()
    }

    fn state<R>(&mut self, f: impl FnOnce(&mut AppState, &mut Context<AppState>) -> R) -> R {
        self.window(|_, cx| AppState::global(cx).update(cx, f))
    }

    /// Draws, and lets animations and what waits for them come to an end.
    fn frame(&mut self) {
        for _ in 0..4 {
            self.window(|window, cx| window.render_frame(cx));
            self.cx.executor().advance_clock(Duration::from_millis(150));
            self.cx.run_until_parked();
        }
    }

    fn press(&mut self, key: &str) {
        self.window(|window, cx| window.press(key, cx));
        self.cx.run_until_parked();
        self.frame();
    }

    fn click(&mut self, id: &'static str) {
        self.window(|window, cx| window.click(id, cx));
        self.cx.run_until_parked();
        self.frame();
    }

    fn shows(&mut self, id: &'static str) -> bool {
        self.window(|window, _| window.try_find(id).is_some())
    }
}
