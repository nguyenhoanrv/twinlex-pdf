//! Pictures of the app without a window on the screen: `screenshot <directory>`. The app starts empty, with its files in that directory.
//! Draws with the real GPU renderer, which GPUI has for macOS and Linux only.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    println!("skipped: GPUI has no offscreen renderer on this system");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() -> anyhow::Result<()> {
    offscreen::run()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod offscreen {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use anyhow::{Context as _, Result};
    use desktop_core::AppDirs;
    use desktop_core::settings::ThemeSetting;
    use gpui_kit::component::TitleBar;
    use gpui_kit::prelude::*;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AnyWindowHandle, App, Bounds, HeadlessAppContext, Window, WindowBounds, WindowOptions, px, size};
    use twinlex_pdf::shell::Shell;
    use twinlex_pdf::state::AppState;
    use twinlex_pdf::{actions, theme};

    struct Stage {
        cx: HeadlessAppContext,
        window: AnyWindowHandle,
        out: PathBuf,
    }

    impl Stage {
        fn new(out: PathBuf, width: f32) -> Result<Self> {
            let mut cx = HeadlessAppContext::with_platform(
                gpui_kit::platform::current_platform(true).text_system(),
                Arc::new(gpui_kit::assets::AllAssets),
                gpui_kit::platform::current_headless_renderer,
            );
            cx.update(|cx| {
                gpui_kit::init(cx);
                theme::init(cx)?;
                AppState::init(AppDirs { data: out.clone(), local_data: out.clone(), config: out.clone() }, cx)?;
                actions::init(cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Default::default(), size: size(px(width), px(900.0)) })),
                    ..TitleBar::window_options()
                };
                gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Shell::new(window, cx))).detach();
                anyhow::Ok(())
            })?;
            cx.run_until_parked();
            let window = cx.update(|cx| cx.windows().first().copied()).context("the window did not open")?;
            Ok(Self { cx, window, out })
        }

        fn window<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> Result<R> {
            self.cx.update_window(self.window, |_, window, cx| f(window, cx))
        }

        fn shot(&mut self, name: &str) -> Result<()> {
            for _ in 0..8 {
                self.window(|window, cx| window.render_frame(cx))?;
                self.cx.run_until_parked();
                self.cx.advance_clock(Duration::from_millis(100));
            }
            let path = self.out.join(name).with_extension("png");
            self.cx.capture_screenshot(self.window)?.save(&path)?;
            println!("{}", path.display());
            Ok(())
        }

        fn press(&mut self, key: &str) -> Result<()> {
            let key = if cfg!(target_os = "macos") { key.replace("main", "cmd") } else { key.replace("main", "ctrl") };
            self.window(|window, cx| window.press(&key, cx))?;
            self.cx.run_until_parked();
            Ok(())
        }
    }

    pub fn run() -> Result<()> {
        let out = std::env::args_os().nth(1).map(PathBuf::from).context("usage: screenshot <directory>")?;
        std::fs::create_dir_all(&out)?;
        for (name, width) in [("full", 1400.0), ("icons", 1000.0), ("narrow", 600.0)] {
            Stage::new(out.clone(), width)?.shot(name)?;
        }
        let mut stage = Stage::new(out, 1400.0)?;
        for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
            stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
            stage.press("main-,")?;
            stage.shot(&format!("settings-{theme:?}"))?;
            stage.press("escape")?;
            stage.shot(&format!("closed-{theme:?}"))?;
            stage.press("main-/")?;
            stage.shot(&format!("shortcuts-{theme:?}"))?;
            stage.press("escape")?;
            stage.window(|window, cx| window.render_frame(cx))?;
        }
        Ok(())
    }
}
