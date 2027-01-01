//! Pictures of the app without a window on the screen: `screenshot <directory> [document.pdf]`. The app starts empty, with its files in that
//! directory. With a document only the reader is drawn. `screenshot <directory> <document.pdf> --memory` scrolls through the document and back instead, and
//! prints the memory it takes; `--notes` draws what its highlights look like, `--library` the shelves, the palette and the
//! statistics of the PDFs beside it, `--chat` the assistant, `--edits` changes
//! to its translation, which it keeps in the files of the document, `--start` the Welcome screen and what stands before a translation,
//! `--queue` translations that run, wait and failed.
//! `--update` draws what is seen of a new version, which a web server must give at 127.0.0.1:8899 from `<directory>/served`.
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
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use anyhow::{Context as _, Result};
    use base64::Engine as _;
    use desktop_core::AppDirs;
    use desktop_core::settings::ThemeSetting;
    use gpui_kit::component::TitleBar;
    use gpui_kit::prelude::*;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AnyWindowHandle, App, Bounds, Context, Entity, HeadlessAppContext, Window, WindowBounds, WindowOptions, px, size};
    use twinlex_pdf::assistant::Assistant;
    use twinlex_pdf::library::Library;
    use twinlex_pdf::models::Load;
    use twinlex_pdf::models::catalog::Catalog;
    use twinlex_pdf::queue::Queue;
    use twinlex_pdf::queue::jobs::{Options, Order};
    use twinlex_pdf::reader::sidebar::Tab;
    use twinlex_pdf::reader::{Reader, Side};
    use twinlex_pdf::shell::{Shell, View};
    use twinlex_pdf::state::AppState;
    use twinlex_pdf::translate::Want;
    use twinlex_pdf::update::Updates;
    use twinlex_pdf::update::install::Kind;
    use twinlex_pdf::update::package::Source;
    use twinlex_pdf::{actions, models, theme};

    struct Stage {
        cx: HeadlessAppContext,
        window: AnyWindowHandle,
        shell: Entity<Shell>,
        out: PathBuf,
    }

    impl Stage {
        fn new(out: PathBuf, width: f32) -> Result<Self> {
            let mut cx = HeadlessAppContext::with_platform(
                gpui_kit::platform::current_platform(true).text_system(),
                Arc::new(gpui_kit::assets::AllAssets),
                gpui_kit::platform::current_headless_renderer,
            );
            cx.allow_parking();
            let opened = Rc::new(RefCell::new(None));
            cx.update(|cx| {
                gpui_kit::init(cx);
                theme::init(cx)?;
                AppState::init(AppDirs { data: out.clone(), local_data: out.clone(), config: out.clone() }, cx)?;
                Queue::init(cx);
                models::init(cx);
                Assistant::init(cx);
                Library::init(cx);
                Updates::init_here(cx);
                Library::global(cx).update(cx, Library::read);
                actions::init(cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Default::default(), size: size(px(width), px(900.0)) })),
                    ..TitleBar::window_options()
                };
                gpui_kit::open_window(options, cx, {
                    let opened = opened.clone();
                    move |window, cx| {
                        let shell = cx.new(|cx| Shell::new(window, cx));
                        *opened.borrow_mut() = Some(shell.clone());
                        shell
                    }
                })
                .detach();
                anyhow::Ok(())
            })?;
            cx.run_until_parked();
            let window = cx.update(|cx| cx.windows().first().copied()).context("the window did not open")?;
            let shell = opened.borrow_mut().take().context("the window did not open")?;
            Ok(Self { cx, window, shell, out })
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

        fn open(&mut self, document: &Path) -> Result<()> {
            let shell = self.shell.clone();
            self.window(|window, cx| shell.update(cx, |shell, cx| shell.open_paths(&[document.into()], window, cx)))?;
            // First the library is looked at, then the files are opened.
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(10));
                self.settle()?;
            }
            Ok(())
        }

        fn update_reader(&mut self, f: impl FnOnce(&mut Reader, &mut Window, &mut Context<Reader>)) -> Result<()> {
            let shell = self.shell.clone();
            self.window(|window, cx| {
                if let Some(reader) = shell.read(cx).reader().cloned() {
                    reader.update(cx, |reader, cx| f(reader, window, cx));
                }
            })
        }

        /// Waits for the backend, which works on threads of its own, and for the pages.
        fn settle(&mut self) -> Result<()> {
            for _ in 0..1000 {
                self.window(|window, cx| window.render_frame(cx))?;
                self.cx.run_until_parked();
                self.cx.advance_clock(Duration::from_millis(100));
                let shell = self.shell.clone();
                let busy = self.window(|_, cx| {
                    let reader = shell.read(cx).reader().map(|reader| reader.read(cx));
                    reader.is_some_and(|reader| !reader.is_drawn(cx))
                })?;
                if !busy {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let shell = self.shell.clone();
            let state = self.window(|_, cx| {
                shell.read(cx).reader().map(|reader| {
                    let reader = reader.read(cx);
                    Side::BOTH.map(|side| {
                        let pane = reader.pane(side).read(cx);
                        (pane.document().is_some(), pane.is_drawn(), pane.reading_page(), pane.error().cloned())
                    })
                })
            })?;
            anyhow::bail!("the pages were not drawn: {state:?}")
        }

        /// Until the providers are there, at most ten seconds.
        fn wait_for_core(&mut self) -> Result<()> {
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(100));
                self.settle()?;
                if self.window(|_, cx| !matches!(Catalog::global(cx).read(cx).providers(), Load::Idle | Load::Loading))? {
                    break;
                }
            }
            // Accounts and models come after the providers.
            self.rest()
        }

        /// Lets what works in the background come to an end.
        fn rest(&mut self) -> Result<()> {
            for _ in 0..15 {
                std::thread::sleep(Duration::from_millis(100));
                self.settle()?;
            }
            Ok(())
        }

        fn press(&mut self, key: &str) -> Result<()> {
            let key = if cfg!(target_os = "macos") { key.replace("main", "cmd") } else { key.replace("main", "ctrl") };
            self.window(|window, cx| window.press(&key, cx))?;
            self.cx.run_until_parked();
            Ok(())
        }
    }

    /// One screen for each frame, so most pages are gone before they are drawn, like a hard flick; then the memory at rest.
    fn scroll_through(out: &Path, document: &Path) -> Result<()> {
        let mut stage = Stage::new(out.into(), 1400.0)?;
        stage.open(document)?;
        let shell = stage.shell.clone();
        let report = |stage: &mut Stage, when: &str| {
            let resident = memory_stats::memory_stats().map_or(0, |m| m.physical_mem) / 1_000_000;
            let (cached, pictures) = stage.window(|_, cx| shell.read(cx).reader().map_or((0, 0), |r| (r.read(cx).cache().bytes(), r.read(cx).cache().len())))?;
            println!("{when}: {resident} MB, of it {} MB in {pictures} pictures", cached / 1_000_000);
            anyhow::Ok(())
        };
        report(&mut stage, "opened")?;
        for pass in 1..=3 {
            for page in (0..700).chain((0..700).rev()) {
                stage.update_reader(|reader, _, cx| reader.go_to_page(page, cx))?;
                stage.window(|window, cx| window.render_frame(cx))?;
                // Each page is drawn in one pass, and only some in the next: both kinds of scrolling.
                if pass == 1 || page % 7 == 0 {
                    stage.cx.run_until_parked();
                }
                if page % 50 == 0 {
                    stage.cx.capture_screenshot(stage.window)?;
                }
            }
            stage.settle()?;
            report(&mut stage, &format!("pass {pass}"))?;
        }
        Ok(())
    }

    fn read(out: &Path, document: &Path) -> Result<()> {
        for (name, width) in [("reader", 1400.0), ("reader-small", 1000.0), ("reader-narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            stage.open(document)?;
            stage.shot(name)?;
        }
        let mut stage = Stage::new(out.into(), 1400.0)?;
        stage.open(document)?;
        for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
            stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
            stage.update_reader(|reader, _, cx| reader.go_to_page(2, cx))?;
            for tab in [Tab::Outline, Tab::Pages] {
                stage.update_reader(|reader, _, cx| reader.open_tab(tab, cx))?;
                stage.settle()?;
                stage.shot(&format!("reader-{tab:?}-{theme:?}"))?;
            }
            stage.press("main-f")?;
            stage.window(|window, cx| window.input("model", cx))?;
            stage.settle()?;
            stage.shot(&format!("reader-find-{theme:?}"))?;
            stage.press("escape")?;
            stage.press("escape")?;
        }
        stage.press("f")?;
        stage.settle()?;
        stage.shot("reader-focus")?;
        stage.press("escape")?;
        stage.update_reader(|reader, _, cx| reader.zoom_by(4.0, Side::Source, None, cx))?;
        stage.settle()?;
        stage.shot("reader-zoomed")
    }

    /// The card of the first highlight, the notes beside the document, and the notebook.
    fn notes(out: &Path, document: &Path) -> Result<()> {
        for (name, width) in [("wide", 1400.0), ("narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
                stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
                stage.open(document)?;
                let mut first = None;
                stage.update_reader(|reader, _, cx| {
                    first = reader.highlights(cx).first().map(|h| h.id.clone());
                    reader.open_tab(Tab::Notes, cx);
                })?;
                let first = first.context("the document has no highlights")?;
                stage.shot(&format!("notes-{name}-{theme:?}"))?;
                stage.update_reader(|reader, window, cx| reader.edit_note_of(&first, window, cx))?;
                stage.settle()?;
                stage.shot(&format!("note-{name}-{theme:?}"))?;
                let shell = stage.shell.clone();
                stage.window(|window, cx| shell.update(cx, |shell, cx| shell.show(View::Notebook, window, cx)))?;
                // The pictures of the pages.
                for _ in 0..40 {
                    std::thread::sleep(Duration::from_millis(20));
                    stage.settle()?;
                }
                stage.shot(&format!("notebook-{name}-{theme:?}"))?;
            }
        }
        Ok(())
    }

    /// The library with every PDF of the directory `document` is in, the palette over it, and the statistics.
    fn library(out: &Path, document: &Path) -> Result<()> {
        let beside = document.parent().context("no directory")?;
        let pdfs: Vec<PathBuf> = std::fs::read_dir(beside)?.filter_map(|entry| Some(entry.ok()?.path())).filter(|path| path.extension().is_some_and(|e| e == "pdf")).collect();
        for (name, width) in [("wide", 1400.0), ("narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            let shell = stage.shell.clone();
            stage.open(document)?;
            stage.window(|window, cx| shell.update(cx, |shell, cx| shell.open_paths(&pdfs, window, cx)))?;
            for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
                stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
                stage.window(|window, cx| shell.update(cx, |shell, cx| shell.show(View::Library, window, cx)))?;
                stage.rest()?;
                stage.shot(&format!("library-{name}-{theme:?}"))?;
                if stage.window(|window, cx| window.try_find(("book-slot", 0usize)).map(|_| window.hover(("book-slot", 0usize), cx)).is_some())? {
                    stage.rest()?;
                    stage.shot(&format!("library-hover-{name}-{theme:?}"))?;
                }
                stage.press("main-k")?;
                stage.window(|window, cx| window.input("bert", cx))?;
                stage.rest()?;
                stage.shot(&format!("palette-{name}-{theme:?}"))?;
                stage.press("escape")?;
                stage.press("escape")?;
                stage.window(|window, cx| shell.update(cx, |shell, cx| shell.show(View::Stats, window, cx)))?;
                stage.rest()?;
                stage.shot(&format!("stats-{name}-{theme:?}"))?;
            }
        }
        Ok(())
    }

    /// From the message that there is a new version to the button that installs it.
    fn update(out: &Path, document: &Path) -> Result<()> {
        const SERVER: &str = "http://127.0.0.1:8899";
        let encoded = |text: String| base64::prelude::BASE64_STANDARD.encode(text);
        let keys = minisign::KeyPair::generate_unencrypted_keypair()?;
        let package = vec![0u8; 3 << 20];
        let signature = minisign::sign(None, &keys.sk, package.as_slice(), Some("version:9.0.0"), None)?;
        let package_entry = serde_json::json!({ "url": format!("{SERVER}/package"), "signature": encoded(signature.to_string()), "size": package.len() });
        let notes = "- Mở sách 700 trang nhanh hơn.\n- **Hỏi cả sách** trả lời kèm số trang.\n\n### Chi tiết\n\n- Sửa lỗi cuộn trên Linux.";
        let list = serde_json::json!({ "version": "9.0.0", "notes": notes, "pub_date": "2027-01-02T03:04:05Z", "platforms": { "here": package_entry } });
        let served = out.join("served");
        std::fs::create_dir_all(&served)?;
        std::fs::write(served.join("latest.json"), list.to_string())?;
        std::fs::write(served.join("package"), &package)?;
        for (name, width) in [("wide", 1400.0), ("narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            stage.open(document)?;
            for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
                let source = Source {
                    list: format!("{SERVER}/latest.json"),
                    key: encoded(keys.pk.to_box()?.to_string()),
                    target: "here",
                    dir: out.join("packages"),
                    allow_http: true,
                };
                source.forget()?;
                let _ = std::fs::remove_file(out.join("update.json"));
                stage.window(|window, cx| {
                    AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme));
                    Updates::global(cx).update(cx, |updates, _| updates.use_source(source, Kind::AppImage(out.join("gone"))));
                    twinlex_pdf::update::dialog::check(window, cx);
                })?;
                stage.rest()?;
                stage.shot(&format!("update-found-{name}-{theme:?}"))?;
                stage.window(|_, cx| Updates::global(cx).update(cx, Updates::download))?;
                stage.rest()?;
                stage.shot(&format!("update-ready-{name}-{theme:?}"))?;
                // There is no app to exchange.
                stage.window(|_, cx| Updates::global(cx).update(cx, Updates::restart))?;
                stage.rest()?;
                stage.shot(&format!("update-failed-{name}-{theme:?}"))?;
                stage.press("escape")?;
                stage.shot(&format!("update-button-{name}-{theme:?}"))?;
            }
        }
        Ok(())
    }

    /// The panels about the translation, the dialogs that change it, and a page with a change.
    fn edits(out: &Path, document: &Path) -> Result<()> {
        for (name, width) in [("wide", 1400.0), ("narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            stage.open(document)?;
            stage.rest()?;
            let mut paragraph = None;
            stage.update_reader(|reader, _, cx| {
                let Some(edits) = reader.edits().cloned() else { return };
                let found = reader.map().all().iter().find(|p| p.raw_translation.len() > 200 && !p.raw_source.contains('\n')).cloned();
                edits.update(cx, |edits, cx| {
                    let term = edits.glossary().first().map(|term| term.source.clone());
                    term.map(|term| edits.set_term(&term, "bản dịch khác", cx));
                    if let Some(p) = &found {
                        let kept = edits.save(p, &format!("{} Câu này vừa được sửa.", p.raw_translation), cx);
                        println!("the edit is kept: {kept:?}");
                    }
                });
                paragraph = found.map(|p| p.id);
            })?;
            let paragraph = paragraph.context("no paragraph to edit")?;
            for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
                stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
                stage.update_reader(|reader, _, cx| reader.go_to_paragraph(&paragraph, cx))?;
                for tab in [Tab::Glossary, Tab::Report] {
                    stage.update_reader(|reader, _, cx| reader.open_tab(tab, cx))?;
                    stage.settle()?;
                    stage.shot(&format!("edits-{tab:?}-{name}-{theme:?}"))?;
                }
                stage.window(|window, cx| window.click("open-review", cx))?;
                stage.shot(&format!("edits-review-{name}-{theme:?}"))?;
                stage.press("escape")?;
                stage.update_reader(|reader, window, cx| reader.edit_paragraph(&paragraph, window, cx))?;
                stage.shot(&format!("edits-paragraph-{name}-{theme:?}"))?;
                stage.press("escape")?;
                stage.update_reader(|reader, window, cx| reader.open_rebuild(window, cx))?;
                stage.shot(&format!("edits-rebuild-{name}-{theme:?}"))?;
                stage.press("escape")?;
            }
        }
        Ok(())
    }

    /// What the assistant answers, with the core and the conversation the files of the app and of the document name.
    fn chat(out: &Path, document: &Path) -> Result<()> {
        for (name, width) in [("wide", 1400.0), ("narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.check_model(cx)))?;
            stage.open(document)?;
            stage.rest()?;
            let mut paragraph = None;
            stage.update_reader(|reader, _, _| paragraph = reader.map().all().iter().find(|p| p.translation.len() > 200).map(|p| p.id.clone()))?;
            let paragraph = paragraph.context("no paragraph to explain")?;
            for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
                stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
                stage.update_reader(|reader, _, cx| reader.go_to_paragraph(&paragraph, cx))?;
                stage.update_reader(|reader, window, cx| {
                    reader.open_paragraph(&paragraph, window, cx);
                    reader.explain(window, cx);
                })?;
                stage.rest()?;
                stage.shot(&format!("explain-{name}-{theme:?}"))?;
                stage.press("escape")?;
                stage.update_reader(|reader, window, cx| {
                    reader.open_paragraph(&paragraph, window, cx);
                    reader.ask_about(window, cx);
                })?;
                stage.rest()?;
                stage.shot(&format!("chat-{name}-{theme:?}"))?;
                stage.press("escape")?;
                stage.press("escape")?;
            }
        }
        Ok(())
    }

    /// The Welcome screen, the Settings of the AI and the Translate dialog, with the core that is found on this machine.
    fn start(out: &Path, document: &Path) -> Result<()> {
        for (name, width) in [("wide", 1400.0), ("narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            let shell = stage.shell.clone();
            for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
                stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
                stage.window(|window, cx| shell.update(cx, |shell, cx| shell.show_welcome(window, cx)))?;
                stage.wait_for_core()?;
                stage.shot(&format!("welcome-{name}-{theme:?}"))?;
                stage.window(|window, cx| window.click("welcome-keys", cx))?;
                stage.shot(&format!("welcome-keys-{name}-{theme:?}"))?;
                stage.open(document)?;
                stage.window(|window, cx| shell.update(cx, |shell, cx| shell.open_translate(Want::ChapterOf(3), window, cx)))?;
                stage.wait_for_core()?;
                stage.shot(&format!("translate-{name}-{theme:?}"))?;
                stage.press("escape")?;
                stage.press("main-,")?;
                stage.wait_for_core()?;
                stage.shot(&format!("settings-ai-{name}-{theme:?}"))?;
                stage.press("escape")?;
            }
        }
        Ok(())
    }

    /// Answers what the app asks a core, fails for one document and never ends for the others.
    const CORE: &str = r#"#!/bin/sh
case "$1 $2" in
  "translate --help") echo "--progress-json"; exit 0 ;;
  *" --help") exit 0 ;;
  "--version "*) echo "twinlex 0"; exit 0 ;;
esac
echo '{"type":"stage","stage":"glossary","message":"Rút thuật ngữ","cost_usd":0}'
case "$*" in
  *fails.pdf*) echo '{"type":"error","message":"Máy chủ từ chối API key.","log_path":null,"cancelled":false}'; exit 1 ;;
esac
echo '{"type":"progress","stage":"translate","percent":40,"current":5,"total":12,"message":"Translate Paragraphs","cost_usd":0.02}'
exec sleep 30
"#;

    /// The queue with a translation that runs, two that wait and one that failed: `fails.pdf`, `first.pdf`, `second.pdf` and `third.pdf` beside `document`.
    fn queue(out: &Path, document: &Path) -> Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        let core = out.join("core.sh");
        std::fs::write(&core, CORE)?;
        std::fs::set_permissions(&core, std::fs::Permissions::from_mode(0o755))?;
        let order = |name: &str| Order {
            pdf: document.with_file_name(name).to_string_lossy().into_owned(),
            out_dir: out.join(format!("{name}-vi")).to_string_lossy().into_owned(),
            pages: None,
            page_count: None,
            options: Options { model: Some("openai/small".into()), ..Default::default() },
            earlier_models: Vec::new(),
            estimate: None,
        };
        for (name, width) in [("wide", 1400.0), ("narrow", 600.0)] {
            let mut stage = Stage::new(out.into(), width)?;
            let shell = stage.shell.clone();
            stage.window(|_, cx| {
                AppState::global(cx).update(cx, |state, cx| {
                    let keys = state.backend().model_config_path().path;
                    if let Some(directory) = Path::new(&keys).parent() {
                        std::fs::create_dir_all(directory)?;
                    }
                    std::fs::write(&keys, "OPENAI_API_KEY=not-a-real-key\n")?;
                    let program = core.to_string_lossy().into_owned();
                    state.change_settings(cx, |s| (s.core_path, s.env_file, s.provider, s.model) = (Some(program), Some(keys), Some("openai".into()), "openai/small".into()));
                    anyhow::Ok(())
                })
            })??;
            stage.rest()?;
            stage.window(|window, cx| shell.update(cx, |shell, cx| shell.show(View::Queue, window, cx)))?;
            stage.shot(&format!("queue-empty-{name}"))?;
            stage.window(|_, cx| {
                Queue::global(cx).update(cx, |queue, cx| ["fails.pdf", "first.pdf", "second.pdf", "third.pdf"].map(|name| queue.translate(order(name), cx)));
            })?;
            for theme in [ThemeSetting::Light, ThemeSetting::Dark] {
                stage.window(|_, cx| AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme)))?;
                for _ in 0..500 {
                    std::thread::sleep(Duration::from_millis(20));
                    stage.window(|window, cx| window.render_frame(cx))?;
                    stage.cx.run_until_parked();
                    if stage.window(|_, cx| Queue::global(cx).read(cx).jobs().active().is_some_and(|job| job.percent == 40.0))? {
                        break;
                    }
                }
                stage.shot(&format!("queue-{name}-{theme:?}"))?;
            }
        }
        Ok(())
    }

    pub fn run() -> Result<()> {
        let out = std::env::args_os().nth(1).map(PathBuf::from).context("usage: screenshot <directory>")?;
        std::fs::create_dir_all(&out)?;
        if let Some(document) = std::env::args_os().nth(2).map(PathBuf::from) {
            return match std::env::args().nth(3).as_deref() {
                Some("--memory") => scroll_through(&out, &document),
                Some("--notes") => notes(&out, &document),
                Some("--edits") => edits(&out, &document),
                Some("--chat") => chat(&out, &document),
                Some("--update") => update(&out, &document),
                Some("--start") => start(&out, &document),
                Some("--queue") => queue(&out, &document),
                Some("--library") => library(&out, &document),
                _ => read(&out, &document),
            };
        }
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
