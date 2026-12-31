//! Pictures of the reader without a window on the screen: `screenshot <directory> <original.pdf> <translation.pdf> [paragraphs.json]`.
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
    use std::future::Future as _;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::task::Poll;
    use std::time::Duration;

    use anyhow::{Context as _, Result, bail, ensure};
    use gpui_kit::component::{ThemeMode, TitleBar};
    use gpui_kit::prelude::*;
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{
        AnyWindowHandle, App, Bounds, Context, Entity, HeadlessAppContext, MouseButton, Pixels, Point, Window, WindowBounds, WindowOptions,
        point, px, size,
    };
    use gpui_reader_probe::Side;
    use gpui_reader_probe::geometry::union;
    use gpui_reader_probe::highlights::HighlightColor;
    use gpui_reader_probe::paragraph_map::ParagraphMap;
    use gpui_reader_probe::reader::{Files, Reader, bind_keys};
    use gpui_reader_probe::theme;

    /// Bytes of text that make a paragraph worth a picture of its card.
    const LONG: usize = 200;

    struct Stage {
        cx: HeadlessAppContext,
        window: AnyWindowHandle,
        reader: Entity<Reader>,
        out: PathBuf,
    }

    impl Stage {
        fn new(files: Files, out: PathBuf) -> Result<Self> {
            let mut cx = HeadlessAppContext::with_platform(
                gpui_kit::platform::current_platform(true).text_system(),
                Arc::new(gpui_kit::assets::Assets),
                gpui_kit::platform::current_headless_renderer,
            );
            let mut opening = cx.update(|cx| {
                gpui_kit::init(cx);
                theme::init(cx)?;
                bind_keys(cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Default::default(), size: size(px(1440.0), px(900.0)) })),
                    ..TitleBar::window_options()
                };
                anyhow::Ok(gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| {
                        let mut reader = Reader::new(window, cx);
                        reader.set_stats(false, cx);
                        reader.open(files, cx);
                        reader
                    })
                }))
            })?;
            cx.run_until_parked();
            let mut poll = std::task::Context::from_waker(std::task::Waker::noop());
            let Poll::Ready(opened) = std::pin::Pin::new(&mut opening).poll(&mut poll) else {
                bail!("the window did not open");
            };
            let (window, reader) = opened?;
            Ok(Self { cx, window, reader, out })
        }

        fn window<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> Result<R> {
            self.cx.update_window(self.window, |_, window, cx| f(window, cx))
        }

        fn update<R>(&mut self, f: impl FnOnce(&mut Reader, &mut Window, &mut Context<Reader>) -> R) -> Result<R> {
            let reader = self.reader.clone();
            self.window(|window, cx| reader.update(cx, |reader, cx| f(reader, window, cx)))
        }

        /// Frames until every page in view is drawn.
        fn settle(&mut self) -> Result<()> {
            for _ in 0..50 {
                self.window(|window, cx| window.render_frame(cx))?;
                self.cx.run_until_parked();
                self.cx.advance_clock(Duration::from_millis(50));
                let reader = self.reader.clone();
                if self.window(|_, cx| reader.read(cx).is_drawn(cx))? {
                    self.window(|window, cx| window.render_frame(cx))?;
                    self.cx.run_until_parked();
                    return self.window(|window, cx| window.render_frame(cx));
                }
            }
            let reader = self.reader.clone();
            let error = self.window(|_, cx| Side::BOTH.iter().find_map(|side| reader.read(cx).pane(*side).read(cx).error().cloned()))?;
            bail!("the pages were not drawn: {}", error.unwrap_or("no error given".into()))
        }

        fn shot(&mut self, name: &str) -> Result<()> {
            self.settle()?;
            let path = self.out.join(name).with_extension("png");
            self.cx.capture_screenshot(self.window)?.save(&path)?;
            println!("{}", path.display());
            Ok(())
        }

        fn at(&mut self, side: Side, page: usize, x: f32, y: f32) -> Result<Point<Pixels>> {
            let reader = self.reader.clone();
            self.window(|_, cx| reader.read(cx).pane(side).read(cx).on_screen(page, [x, y, x, y]))?
                .map(|r| point(px(r.left), px(r.top)))
                .context("no such page")
        }

        fn click(&mut self, at: Point<Pixels>) -> Result<()> {
            self.window(|window, cx| {
                window.pointer_down(at, MouseButton::Left, cx);
                window.pointer_up(at, MouseButton::Left, cx);
            })?;
            self.cx.run_until_parked();
            Ok(())
        }
    }

    /// Middle of a paragraph on a page, as fractions of the page.
    fn middle(map: &ParagraphMap, page: usize, side: Side, longer_than: usize) -> Option<(f32, f32)> {
        let paragraph = map.on_page(page).find(|p| p.source.len() > longer_than)?;
        let b = union(paragraph.boxes(side))?;
        Some(((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0))
    }

    pub fn run() -> Result<()> {
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        let (out, source, translation, paragraphs) = match args.as_slice() {
            [out, source, translation] => (out, source, translation, None),
            [out, source, translation, paragraphs] => (out, source, translation, Some(paragraphs)),
            _ => bail!("usage: screenshot <directory> <original.pdf> <translation.pdf> [paragraphs.json]"),
        };
        ensure!(Path::new(out).is_dir(), "no directory {}", out.display());
        let map = paragraphs.map(|p| ParagraphMap::load(p)).transpose()?.unwrap_or_default();
        let files = Files { source: source.clone(), translation: translation.clone(), paragraphs: paragraphs.cloned() };
        let mut stage = Stage::new(files, out.clone())?;
        stage.shot("light")?;

        // Translated text may start pages later.
        let page = (0..100).find(|page| middle(&map, *page, Side::Source, LONG).is_some()).unwrap_or(0);
        stage.update(|reader, _, cx| reader.go_to_page(page, cx))?;
        stage.settle()?;

        // A drag over text, then the bar that comes with it.
        let (x, y) = middle(&map, page, Side::Source, LONG).unwrap_or((0.4, 0.4));
        let (from, to) = (stage.at(Side::Source, page, x - 0.15, y)?, stage.at(Side::Source, page, x + 0.1, y + 0.05)?);
        stage.window(|window, cx| window.drag(from, to, cx))?;
        stage.cx.run_until_parked();
        stage.shot("selection")?;
        stage.update(|reader, _, cx| reader.mark(HighlightColor::Green, cx))?;
        stage.window(|window, cx| window.press("escape", cx))?;
        stage.shot("highlight")?;

        if let Some((x, y)) = middle(&map, page, Side::Translation, LONG) {
            let at = stage.at(Side::Translation, page, x, y)?;
            stage.click(at)?;
            stage.shot("card")?;
            stage.window(|window, cx| {
                window.press("n", cx);
                window.input("Đoạn này nên đọc lại: chữ Việt có dấu.", cx);
            })?;
            stage.shot("note")?;
            stage.update(|reader, window, cx| reader.save_note(window, cx))?;
            stage.shot("note-saved")?;
            stage.window(|window, cx| window.press("escape", cx))?;
        }
        stage.update(|_, _, cx| theme::set_mode(ThemeMode::Dark, cx))?;
        stage.shot("dark")?;
        if let Some((x, y)) = middle(&map, page, Side::Source, LONG) {
            let at = stage.at(Side::Source, page, x, y)?;
            stage.click(at)?;
            stage.shot("dark-card")?;
            stage.window(|window, cx| window.press("escape", cx))?;
        }
        stage.update(|_, _, cx| theme::set_mode(ThemeMode::Light, cx))?;
        stage.update(|reader, _, cx| reader.go_to_page(page + 1, cx))?;
        stage.shot("next-page")?;
        stage.update(|reader, _, cx| reader.zoom_by(5.0, Side::Source, None, cx))?;
        stage.shot("zoom")?;
        stage.update(|reader, _, cx| {
            reader.zoom_fit(cx);
            reader.toggle_solo(Side::Translation, cx);
        })?;
        stage.shot("solo")
    }
}
