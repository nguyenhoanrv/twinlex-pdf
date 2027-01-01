// The core that tests start is a shell script, so what needs it runs on Unix only, and leaves some helpers without a use elsewhere.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

#[cfg(unix)]
mod assistant;
mod data;
#[cfg(unix)]
mod core;
mod documents;
#[cfg(unix)]
mod editing;
mod edits;
mod estimates;
mod jobs;
mod library;
mod notes;
mod opening;
mod outlines;
mod palette;
#[cfg(unix)]
mod panels;
mod pdf;
#[cfg(unix)]
mod models;
mod reader;
mod reports;
#[cfg(unix)]
mod queue;
#[cfg(unix)]
mod translate;
#[cfg(unix)]
mod welcome;
mod scrolling;
mod shell;
mod stats;
mod toasts;
#[cfg(unix)]
mod updates;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use desktop_core::AppDirs;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, App, Bounds, Context, Entity, TestAppContext, Window, WindowBounds, WindowOptions, px, size};
use tempfile::TempDir;

use crate::assistant::Assistant;
use crate::library::Library;
use crate::queue::Queue;
use crate::shell::Shell;
use crate::state::AppState;
use crate::models::accounts::Accounts;
use crate::update::install::Kind;
use crate::update::package::Source;
use crate::update::{Memory, Updates};
use crate::{actions, theme};

/// The whole app in a headless window, with its files in a directory of its own.
struct Ui<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    home: TempDir,
    /// The documents of the test.
    files: pdf::Files,
}

fn dirs(home: &Path) -> AppDirs {
    AppDirs { data: home.into(), local_data: home.join("local"), config: home.join("config") }
}

/// A list of new versions that is not there.
fn nowhere(home: &Path) -> Source {
    Source { list: "http://127.0.0.1:9/latest.json".into(), key: String::new(), target: "test", dir: home.join("packages"), allow_http: true }
}

impl<'a> Ui<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        Self::sized(cx, 1400.0)
    }

    fn sized(cx: &'a mut TestAppContext, width: f32) -> Self {
        #[cfg(unix)]
        core::use_fakes();
        let home = tempfile::tempdir().unwrap();
        let opened = Rc::new(RefCell::new(None));
        let _opening = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx).unwrap();
            AppState::init(dirs(home.path()), cx).unwrap();
            Queue::init(cx);
            crate::models::init(cx);
            Assistant::init(cx);
            Library::init(cx);
            Updates::init(nowhere(home.path()), Kind::AppImage(home.path().join("app")), Memory(home.path().join("update.json")), cx);
            Library::global(cx).update(cx, Library::read);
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
        // In front, as where people press its buttons: GPUI sends commands another way when no window is.
        let _ = cx.update_window(window, |_, window, _| window.activate_window());
        cx.run_until_parked();
        let mut ui = Self { cx, window, shell, home, files: pdf::Files::new() };
        ui.frame();
        ui
    }

    /// Opens files as if they were dropped on the window.
    fn open_all(&mut self, paths: &[PathBuf]) {
        let shell = self.shell.clone();
        self.window(|window, cx| shell.update(cx, |shell, cx| shell.open_paths(paths, window, cx)));
        self.frame();
    }

    fn open(&mut self, path: &Path) {
        self.open_all(&[path.into()]);
    }

    /// Draws until `done`: the backend works on threads of its own, which the clock of the test does not move.
    fn wait_until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "waited too long until {what}");
            std::thread::sleep(Duration::from_millis(2));
            self.frame();
        }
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
            self.window(|window, cx| {
                Queue::global(cx).update(cx, |queue, cx| queue.hear(cx));
                Accounts::global(cx).update(cx, |accounts, cx| accounts.hear(cx));
                Assistant::global(cx).update(cx, |assistant, cx| assistant.hear(cx));
                Updates::global(cx).update(cx, |updates, cx| updates.hear(cx));
                window.render_frame(cx);
            });
            self.cx.executor().advance_clock(Duration::from_millis(150));
            self.cx.run_until_parked();
        }
    }

    fn press(&mut self, key: &str) {
        self.window(|window, cx| window.press(key, cx));
        self.cx.run_until_parked();
        self.frame();
    }

    fn click(&mut self, id: impl Into<gpui_kit::ElementId>) {
        self.window(|window, cx| window.click(id, cx));
        self.cx.run_until_parked();
        self.frame();
    }

    fn shows(&mut self, id: impl Into<gpui_kit::ElementId>) -> bool {
        self.window(|window, _| window.try_find(id).is_some())
    }
}
