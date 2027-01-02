//! Opening the app, and saying why when it cannot open.

use std::panic::catch_unwind;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use cargo_packager_resource_resolver::{PackageFormat, current_format, resources_dir};
use desktop_core::{AppDirs, core_locator, old_core_files};
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, Entity, WindowBounds, WindowOptions, px, size};
use tokio::sync::mpsc;

use crate::assistant::Assistant;
use crate::actions::{self, Quit};
use crate::library::Library;
use crate::queue::Queue;
use crate::shell::Shell;
use crate::state::AppState;
use crate::update::Updates;
use crate::{APP_ID, APP_NAME, models, onboarding, theme};

pub fn run() {
    let (files, mut opened) = mpsc::unbounded_channel::<Vec<PathBuf>>();
    // The system hands over no screen or no graphics driver as a panic inside the platform.
    let Ok(application) = catch_unwind(gpui_kit::application) else {
        fail("Không khởi động được giao diện: máy không có màn hình hoặc trình điều khiển đồ họa phù hợp.");
    };
    // Files opened from Finder arrive as URLs, on other systems as arguments.
    let from_system = files.clone();
    application.on_open_urls(move |urls| {
        let _ = from_system.send(urls.iter().filter_map(|url| url::Url::parse(url).ok()?.to_file_path().ok()).collect());
    });
    let _ = files.send(std::env::args_os().skip(1).map(PathBuf::from).filter(|path| path.is_file()).collect());
    application.with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        cx.set_app_identity(APP_ID, APP_NAME);
        let opening = match prepare(cx) {
            Ok(()) => open_window(cx),
            Err(error) => fail(&format!("Không mở được {APP_NAME}: {error:#}")),
        };
        cx.activate(true);
        cx.spawn(async move |cx| {
            let (window, shell) = match opening.await {
                Ok(opened) => opened,
                Err(error) => fail(&format!("Không mở được cửa sổ. Máy cần trình điều khiển đồ họa mới hơn (Metal, Direct3D 11 hoặc Vulkan). Chi tiết: {error:#}")),
            };
            cx.update(|cx| Updates::global(cx).update(cx, Updates::watch));
            while let Some(paths) = opened.recv().await {
                // Fails only when the window is gone.
                let _ = window.update(cx, |_, window, cx| shell.update(cx, |shell, cx| shell.open_paths(&paths, window, cx)));
            }
        })
        .detach();
    });
}

/// Everything the window needs, in the order it needs it.
fn prepare(cx: &mut App) -> Result<()> {
    // Without them the core is found elsewhere.
    if let Some(dir) = resources() {
        core_locator::set_resource_dir(dir);
    }
    gpui_kit::init(cx);
    theme::init(cx).context("không nạp được phông chữ")?;
    AppState::init(AppDirs::of(APP_ID).map_err(anyhow::Error::msg)?, cx)?;
    Queue::init(cx);
    models::init(cx);
    Assistant::init(cx);
    Library::init(cx);
    Updates::init_here(cx);
    AppState::global(cx).update(cx, |state, cx| {
        state.check_core(cx);
        state.check_model(cx);
    });
    Queue::global(cx).update(cx, |queue, cx| queue.read_runs(cx));
    Library::global(cx).update(cx, Library::read);
    std::thread::spawn(old_core_files::remove_old_core_files);
    actions::init(cx);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    Ok(())
}

/// Where the packager put what comes with the app. `None` for a build that it did not make.
fn resources() -> Option<PathBuf> {
    match current_format().ok()? {
        PackageFormat::AppImage => appimage_resources(&std::env::current_exe().ok()?),
        format => resources_dir(format).ok(),
    }
}

/// The resolver knows only an AppImage that is mounted. Without FUSE it unpacks itself into another folder and runs from there.
pub(crate) fn appimage_resources(exe: &Path) -> Option<PathBuf> {
    Some(exe.parent()?.parent()?.join("lib").join(exe.file_name()?))
}

fn open_window(cx: &mut App) -> gpui_kit::Task<Result<(AnyWindowHandle, Entity<Shell>)>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1400.0), px(900.0)), cx))),
        window_min_size: Some(size(px(420.0), px(560.0))),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| {
            let mut shell = Shell::new(window, cx);
            if onboarding::is_needed(cx) {
                shell.show_welcome(window, cx);
            }
            shell
        })
    })
}

/// Tells the user in a message box of the system, which needs no graphics driver, and quits.
fn fail(message: &str) -> ! {
    eprintln!("{message}");
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(APP_NAME).set_description(message).show();
    std::process::exit(1);
}
