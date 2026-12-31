//! `gpui-reader-probe <original.pdf> <translation.pdf> [paragraphs.json]`

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::{App, AsyncApp, Bounds, Entity, WindowBounds, WindowOptions, px, size};
use gpui_reader_probe::Side;
use gpui_reader_probe::reader::{Files, Quit, Reader, bind_keys};
use gpui_reader_probe::theme;

const USAGE: &str = "usage: gpui-reader-probe [--check-scroll <passes>] <original.pdf> <translation.pdf> [paragraphs.json]

  --check-scroll <passes>   scroll to the end and back that many times, print the memory after each pass, then quit;
                            the window opens without taking the keyboard. Fails when a page cannot be shown.";

/// Longest wait for the first pages, and for the pages after a pass.
const PATIENCE: Duration = Duration::from_secs(60);

struct Arguments {
    files: Files,
    check_scroll: Option<usize>,
}

fn arguments() -> Result<Arguments> {
    let mut args = std::env::args_os().skip(1).peekable();
    let check_scroll = if args.next_if(|a| a == "--check-scroll").is_some() {
        let passes = args.next().context("--check-scroll needs a number")?;
        Some(passes.to_string_lossy().parse().context("--check-scroll needs a number")?)
    } else {
        None
    };
    let mut paths = args.map(PathBuf::from);
    let (Some(source), Some(translation), paragraphs, None) = (paths.next(), paths.next(), paths.next(), paths.next()) else {
        bail!("{USAGE}");
    };
    for path in [&source, &translation].into_iter().chain(&paragraphs) {
        ensure!(path.is_file(), "không có file {}", path.display());
    }
    Ok(Arguments { files: Files { source, translation, paragraphs }, check_scroll })
}

fn main() -> ExitCode {
    let arguments = match arguments() {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("{error:#}");
            return ExitCode::from(2);
        }
    };
    // `Application::run` does not return on macOS, so a check leaves through `exit`.
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        if let Err(error) = start(arguments, cx) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
    });
    ExitCode::SUCCESS
}

fn start(Arguments { files, check_scroll }: Arguments, cx: &mut App) -> Result<()> {
    gpui_kit::init(cx);
    theme::init(cx)?;
    bind_keys(cx);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let checking = check_scroll.is_some();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1440.0), px(900.0)), cx))),
        window_min_size: Some(size(px(720.0), px(480.0))),
        focus: !checking,
        ..TitleBar::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| {
            let mut reader = Reader::new(window, cx);
            reader.open(files, cx);
            reader
        })
    });
    if !checking {
        cx.activate(true);
    }
    cx.spawn(async move |cx| {
        let done = async {
            let (_, reader) = opening.await.context("không mở được cửa sổ")?;
            match check_scroll {
                Some(passes) => scroll_check(reader, passes, cx).await.map(|()| true),
                None => Ok(false),
            }
        }
        .await;
        match done {
            Ok(false) => {}
            Ok(true) => std::process::exit(0),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
        }
    })
    .detach();
    Ok(())
}

async fn until_drawn(reader: &Entity<Reader>, cx: &mut AsyncApp) -> Result<()> {
    let start = Instant::now();
    loop {
        let (drawn, error) = reader.read_with(cx, |reader, cx| {
            let error = Side::BOTH.iter().find_map(|side| reader.pane(*side).read(cx).error().cloned());
            (reader.is_drawn(cx), error)
        });
        if let Some(error) = error {
            bail!("{error}");
        }
        if drawn {
            return Ok(());
        }
        ensure!(start.elapsed() < PATIENCE, "các trang không hiện sau {} giây", PATIENCE.as_secs());
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
}

fn report(label: &str, reader: &Entity<Reader>, cx: &mut AsyncApp) {
    let (bytes, pictures) = reader.read_with(cx, |reader, _| (reader.cache().bytes(), reader.cache().len()));
    let resident = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
    println!("{label}: resident {} MB, page cache {} MB in {pictures} pages", resident / 1_000_000, bytes / 1_000_000);
}

/// Scrolls one screen per frame, so every page is asked for and most are gone before they are drawn, like a hard flick.
async fn scroll_check(reader: Entity<Reader>, passes: usize, cx: &mut AsyncApp) -> Result<()> {
    let start = Instant::now();
    until_drawn(&reader, cx).await?;
    println!("first pages after {} ms", start.elapsed().as_millis());
    report("opened", &reader, cx);
    for pass in 1..=passes {
        for down in [true, false] {
            loop {
                let at_end = reader.update(cx, |reader, cx| {
                    let pane = reader.pane(Side::Source).clone();
                    let (top, max, step) = {
                        let pane = pane.read(cx);
                        (pane.scroll_top(), pane.layout().max_scroll(), pane.layout().viewport().1)
                    };
                    let next = if down { top + step } else { top - step };
                    pane.update(cx, |pane, cx| pane.scroll_to(next, cx));
                    cx.notify();
                    if down { next >= max } else { next <= 0.0 }
                });
                cx.background_executor().timer(Duration::from_millis(16)).await;
                if at_end {
                    break;
                }
            }
        }
        until_drawn(&reader, cx).await?;
        report(&format!("pass {pass}"), &reader, cx);
    }
    cx.background_executor().timer(Duration::from_secs(30)).await;
    report("30 s later", &reader, cx);
    Ok(())
}
