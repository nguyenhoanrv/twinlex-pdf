//! Opening a document: the files, its place in the library, the page it was left at.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use desktop_core::recents::{Probe, RecentEntry};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, Task, Window};
use serde_json::Value;

use super::document::Document;
use super::editing::copy_name;
use super::outline::{self, Outline};
use crate::page_set::PageSet;
use super::pane::Partial;
use super::paragraph_map::ParagraphMap;
use super::{Reader, ReaderEvent, Side};
use crate::edits::{self, LastRun};
use crate::notes::Status;
use crate::queue::Queue;
use crate::shell::Goal;
use crate::state::AppState;
use crate::toasts::Message;
use crate::translate::Want;

/// Pages read to find headings by the size of their text. A thicker book is read up to here.
const MOST_PAGES_READ: usize = 1500;

/// A translation on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Translation {
    pub out_dir: String,
    /// The translated PDF.
    pub pdf: PathBuf,
    /// The translated pages as the core writes them, `None` for all.
    pub pages: Option<String>,
    pub title: Option<String>,
    pub title_vi: Option<String>,
    pub from_japanese: bool,
    /// It has no paragraph map: pages cannot be added to it or translated again, only all of it.
    pub whole_only: bool,
    /// Why it has none, in the core's words.
    pub unlinked: Option<SharedString>,
    /// The core's `result.json`.
    pub result: Arc<Value>,
}

impl From<&Probe> for Translation {
    fn from(probe: &Probe) -> Self {
        let text = |key: &str| probe.result.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        Self {
            out_dir: probe.out_dir.clone(),
            pdf: PathBuf::from(&probe.mono),
            pages: text("pages"),
            title: text("title"),
            title_vi: text("title_vi"),
            from_japanese: text("source_lang").as_deref() == Some("ja"),
            unlinked: text("paragraph_map_error").map(|why| format!("Lõi không dựng được bản đồ đoạn: {why}").into()),
            result: Arc::new(probe.result.clone()),
            whole_only: text("paragraph_map_error").is_some() || probe.result.get("paragraph_count").is_none_or(|count| count.is_null()),
        }
    }
}

/// Counts the writes of a translation made in parts, in each of its files.
fn book_rev(file: &Value) -> u64 {
    file["book_rev"].as_u64().unwrap_or_default()
}

pub(super) struct OpenDocument {
    pub pdf: String,
    pub translation: Option<Translation>,
    pub titles: (Option<String>, Option<String>),
    /// Files that are still being opened.
    waiting: usize,
    /// The original is there and at the page it was left at: from now on the page being read is remembered.
    ready: bool,
    reported: Option<usize>,
    outline: Task<()>,
    /// The map and the PDF are not from the same write, which the user has not been told yet.
    pub out_of_step: bool,
}

impl OpenDocument {
    pub fn new(pdf: String) -> Self {
        Self { pdf, translation: None, titles: (None, None), waiting: 0, ready: false, reported: None, outline: Task::ready(()), out_of_step: false }
    }

    /// A file is still being opened.
    pub fn is_waiting(&self) -> bool {
        self.waiting > 0
    }

    pub fn is_translated(&self) -> bool {
        self.translation.is_some()
    }

    /// The name of the document, and a second line with the original title or the name of the file.
    pub fn names(&self) -> (String, Option<String>) {
        let file = Path::new(&self.pdf).file_name().unwrap_or_default().to_string_lossy().into_owned();
        match &self.titles {
            (Some(title), Some(translated)) => (translated.clone(), Some(title.clone())),
            (Some(title), None) | (None, Some(title)) => (title.clone(), Some(file)),
            (None, None) => (file, None),
        }
    }
}

impl Reader {
    pub fn path(&self) -> &str {
        &self.document.pdf
    }

    pub fn name(&self) -> String {
        self.document.names().0
    }

    pub fn translation(&self) -> Option<&Translation> {
        self.document.translation.as_ref()
    }

    /// Opens the document of this reader with its translation, at the page it was left at, and puts it first in the library.
    pub fn open(&mut self, goal: Option<Goal>, window: &mut Window, cx: &mut Context<Self>) {
        let asked = goal.as_ref().map(|goal| goal.page);
        self.goal = goal;
        self.pane(Side::Source).clone().update(cx, |pane, cx| pane.set_loading(cx));
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let pdf = self.document.pdf.clone();
        let looking = state.read(cx).run(async move {
            let known = backend.list_recents().await?.into_iter().map(|view| view.entry).find(|entry| entry.pdf == pdf);
            let translation = backend.probe_translation(pdf.clone()).await?;
            let entry = match &translation {
                Some(probe) => RecentEntry::translated(&pdf, &probe.result),
                None => RecentEntry::untranslated(&pdf, known.clone()),
            };
            if let Some(entry) = entry
                && let Err(why) = backend.add_recent(entry).await
            {
                eprintln!("cannot add {pdf} to the library: {why}");
            }
            Ok((known, translation))
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = looking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (known, translation) = found.unwrap_or_else(|why| {
                    eprintln!("cannot look for a translation: {why}");
                    (None, None)
                });
                // The library counts pages from 1.
                let read = known.as_ref().and_then(|entry| entry.last_page).map_or(0, |page| page.saturating_sub(1) as usize);
                let page = asked.unwrap_or(read);
                this.document.titles = known.map_or((None, None), |entry| (entry.title, entry.title_vi));
                this.open_source(page, asked.is_none(), window, cx);
                if let Some(probe) = &translation {
                    this.set_translation(Translation::from(probe), page, cx);
                }
            });
        })
        .detach();
    }

    /// Shows the translation the core has just made.
    pub fn look_for_translation(&mut self, cx: &mut Context<Self>) {
        let state = AppState::global(cx).read(cx);
        let (backend, pdf) = (state.backend().clone(), self.document.pdf.clone());
        let looking = state.run_after_saves(async move { backend.probe_translation(pdf).await });
        cx.spawn(async move |this, cx| {
            let found = looking.await;
            let _ = this.update(cx, |this, cx| match found {
                Ok(Some(probe)) => {
                    let page = this.reading_page(cx);
                    this.set_translation(Translation::from(&probe), page, cx);
                }
                Ok(None) => {}
                Err(why) => eprintln!("cannot look for the new translation: {why}"),
            });
        })
        .detach();
    }

    fn open_source(&mut self, page: usize, say_where: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.pane(Side::Source).clone().update(cx, |pane, _| pane.open_at(page));
        let path = PathBuf::from(&self.document.pdf);
        let opening = cx.background_spawn(async move { Document::open(&path) });
        self.document.waiting += 1;
        cx.spawn_in(window, async move |this, cx| {
            let document = opening.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_document(Side::Source, document, cx);
                let pane = this.pane(Side::Source).read(cx);
                this.document.ready = pane.document().is_some();
                if say_where && page > 0 && this.document.ready && pane.layout().page_count() > page {
                    let reader = cx.weak_entity();
                    Message::new(format!("Tiếp tục ở trang {}, chỗ bạn đọc lần trước", page + 1))
                        .scope(this.document.pdf.clone())
                        .action("Về trang đầu", move |_, cx| {
                            let _ = reader.update(cx, |this, cx| this.go_to_page(0, cx));
                        })
                        .show(window, cx);
                }
            });
        })
        .detach();
    }

    /// Shows a translation: the first one of this document, or the one just made in place of the old one. The old pages stay until the new
    /// file is open.
    pub fn set_translation(&mut self, translation: Translation, page: usize, cx: &mut Context<Self>) {
        let first = self.document.translation.is_none();
        let pane = self.pane(Side::Translation).clone();
        if first {
            self.narrow_side = Side::Translation;
            pane.update(cx, |pane, cx| {
                pane.set_loading(cx);
                pane.open_at(page);
            });
        }
        if translation.title.is_some() || translation.title_vi.is_some() {
            self.document.titles = (translation.title.clone(), translation.title_vi.clone());
        }
        let path = translation.pdf.clone();
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let out_dir = translation.out_dir.clone();
        self.open_notes(&out_dir, cx);
        self.open_edits(&out_dir, cx);
        self.open_chat_of(&out_dir, cx);
        let result = translation.result.clone();
        let written = book_rev(&result);
        self.document.translation = Some(translation);
        self.document.waiting += 2;
        let opening = cx.background_spawn(async move { Document::open(&path) });
        let baseline = state.read(cx).run({
            let (backend, out_dir) = (backend.clone(), out_dir.clone());
            async move { backend.load_rebuild_baseline(out_dir).await }
        });
        let last_run = cx.background_spawn({
            let out_dir = out_dir.clone();
            async move { edits::read_last_run(&out_dir, &result) }
        });
        let review = state.read(cx).run({
            let (backend, out_dir) = (backend.clone(), out_dir.clone());
            async move { backend.load_review(out_dir).await }
        });
        let map = state.read(cx).run(async move { backend.load_paragraph_map(out_dir).await });
        let map = cx.background_spawn(async move {
            let parse = |file: Value| Ok((ParagraphMap::parse(&file).map_err(|e| format!("{e:#}"))?, book_rev(&file)));
            map.await.and_then(|file| file.map(parse).transpose())
        });
        cx.spawn(async move |this, cx| {
            let document = opening.await;
            let _ = this.update(cx, |this, cx| this.set_document(Side::Translation, document, cx));
            let (map, baseline, last_run) = (map.await, baseline.await, last_run.await);
            let review = review.await.unwrap_or_else(|why| {
                eprintln!("cannot read review.jsonl: {why}");
                Vec::new()
            });
            let _ = this.update(cx, |this, cx| {
                this.document.waiting -= 1;
                this.report_tab.review = Arc::new(review);
                let map = map.unwrap_or_else(|why| {
                    eprintln!("cannot read paragraphs.json: {why}");
                    if let Some(translation) = &mut this.document.translation {
                        translation.unlinked = Some(format!("Không đọc được bản đồ đoạn (paragraphs.json): {why}").into());
                    }
                    None
                });
                this.document.out_of_step = map.as_ref().is_some_and(|(_, rev)| *rev != written);
                this.set_map(map.map(|(map, _)| map).unwrap_or_default(), cx);
                let baseline = baseline.unwrap_or_else(|why| {
                    eprintln!("cannot read what the last run applied: {why}");
                    Default::default()
                });
                if let Some(edits) = this.edits().cloned() {
                    let last_run = LastRun { map: this.map.clone(), baseline, ..last_run };
                    edits.update(cx, |edits, cx| edits.set_last_run(last_run, cx));
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The app or the machine went down while the core was putting new files in place: light may fall on the wrong paragraph.
    pub(super) fn say_out_of_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // While the document is being translated the files are about to change anyway.
        if !self.document.out_of_step || Queue::global(cx).read(cx).jobs().active().is_some_and(|job| job.order.pdf == self.document.pdf) {
            return;
        }
        self.document.out_of_step = false;
        let reader = cx.weak_entity();
        Message::error(
            "Có thể app bị tắt đột ngột lúc đang dịch thêm, nên làm sáng chéo có thể lệch. Hãy dịch lại để đồng bộ; trước đó chưa dịch thêm được.",
        )
        .title("Bản dịch và bản đồ đoạn không cùng một lần ghi")
        .scope(self.document.pdf.clone())
        .action("Dịch lại…", move |_, cx| {
            let _ = reader.update(cx, |_, cx| cx.emit(ReaderEvent::Translate(Want::Rest)));
        })
        .show(window, cx);
    }

    /// Goes to the highlight or the paragraph this document was opened for, once the pages and the notes are there.
    pub(super) fn reach_goal(&mut self, cx: &mut Context<Self>) {
        let ready = self.document.ready && self.document.waiting == 0;
        if self.goal.is_none() || !ready || self.notes().is_some_and(|notes| *notes.read(cx).status() == Status::Loading) {
            return;
        }
        let Some(goal) = self.goal.take() else { return };
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| {
                if let Some(id) = goal.highlight {
                    this.go_to_highlight(&id, cx);
                } else if let Some(id) = goal.paragraph {
                    this.go_to_paragraph(&id, cx);
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Goes somewhere else in the document that is open.
    pub fn go_to_goal(&mut self, goal: Goal, cx: &mut Context<Self>) {
        self.go_to_page(goal.page, cx);
        self.goal = Some(goal);
        self.reach_goal(cx);
    }

    fn set_document(&mut self, side: Side, document: anyhow::Result<Document>, cx: &mut Context<Self>) {
        self.document.waiting -= 1;
        self.pane(side).clone().update(cx, |pane, cx| pane.set_document(document, cx));
        let top = self.pane(side).read(cx).scroll_top();
        self.last_scroll[side.index()] = top;
        self.sync.lead(Side::Source);
        self.find.forget(side);
        self.marking.forget_places();
        self.editing.show_again();
        self.panel.forget_pictures();
        self.read_outline(cx);
        cx.notify();
    }

    pub fn set_map(&mut self, map: ParagraphMap, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.map, Arc::new(map));
        self.marking.forget_places();
        self.editing.show_again();
        if !old.is_empty() {
            self.follow_highlights(old, cx);
        }
        self.read_outline(cx);
        cx.notify();
    }

    /// The pages with a translation. `None` when all of them have one, or none has.
    pub(super) fn translated_pages(&self, pages: usize) -> Option<PageSet> {
        let spec = self.document.translation.as_ref()?.pages.as_deref()?;
        PageSet::parse(spec, pages).filter(|set| *set != PageSet::whole(pages))
    }

    /// Reads the table of contents once every file is there: the one of the translation, else the one of the original, else one made from the
    /// headings. The chapters always come from the original.
    fn read_outline(&mut self, cx: &mut Context<Self>) {
        if self.document.waiting > 0 {
            return;
        }
        let documents = Side::BOTH.map(|side| self.pane(side).read(cx).document().cloned());
        let Some(source) = documents[0].clone().or_else(|| documents[1].clone()) else {
            self.panel.set_outline(Outline::default());
            return;
        };
        let translation = documents[1].clone();
        let pages = source.pages().len();
        let partial = self.translated_pages(pages);
        let map = self.map.clone();
        let titled = match (&partial, map.is_empty()) {
            (_, true) => PageSet::default(),
            (Some(translated), _) => translated.clone(),
            (None, _) => PageSet::whole(pages),
        };
        let reading = cx.background_spawn(async move {
            let of = |document: &Document| {
                document.outline().unwrap_or_else(|error| {
                    eprintln!("cannot read the table of contents: {error:#}");
                    Vec::new()
                })
            };
            let original = of(&source);
            let chapters = outline::chapters(&original, pages);
            let own = translation.map(|t| of(&t)).filter(|entries| !entries.is_empty()).unwrap_or(original);
            if !own.is_empty() {
                return (Outline { entries: own, generated: false }, chapters);
            }
            let mut lines = Vec::new();
            for page in (0..pages.min(MOST_PAGES_READ)).filter(|page| !titled.has(*page)) {
                match source.text_lines(page) {
                    Ok(found) => lines.extend(found),
                    Err(error) => eprintln!("page {}: cannot read its text: {error:#}", page + 1),
                }
            }
            let mut entries = outline::from_titles(&map, &titled);
            entries.extend(outline::from_text(&lines));
            entries.sort_by_key(|entry| entry.page);
            (Outline { generated: !entries.is_empty(), entries }, chapters)
        });
        self.document.outline = cx.spawn(async move |this, cx| {
            let (outline, chapters) = reading.await;
            let _ = this.update(cx, |this, cx| {
                this.panel.set_outline(outline);
                let partial = partial.map(|translated| Partial { translated, chapters });
                this.pane(Side::Translation).clone().update(cx, |pane, cx| pane.set_partial(partial, cx));
                cx.notify();
            });
        });
    }

    /// Tells the library which page is being read.
    pub(super) fn report_page(&mut self, cx: &mut Context<Self>) {
        let page = self.reading_page(cx);
        if self.document.ready && self.document.reported != Some(page) {
            self.document.reported = Some(page);
            let Ok(page) = u32::try_from(page + 1) else { return };
            AppState::global(cx).update(cx, |state, cx| state.read_page(&self.document.pdf, page, cx));
        }
    }

    /// Saves a copy of the translated PDF. Edits that are not in the file yet are mentioned first.
    pub(super) fn save_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.edits().map_or(0, |edits| edits.read(cx).waiting());
        if waiting == 0 {
            self.pick_copy(window, cx);
            return;
        }
        let this = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (save, rebuild) = (this.clone(), this.clone());
            let footer = DialogFooter::new()
                .child(Button::new("copy-as-is").outline().label("Lưu bản hiện có").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let _ = save.update(cx, |this, cx| this.pick_copy(window, cx));
                }))
                .child(Button::new("copy-rebuild").primary().label("Xem và dựng lại").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let _ = rebuild.update(cx, |this, cx| this.open_rebuild(window, cx));
                }));
            dialog
                .title(format!("Còn {waiting} chỗ sửa chưa vào file PDF"))
                .on_ok(|_, _, _| false)
                .child("Bản lưu lấy từ file PDF hiện có. Dựng lại trước thì bản lưu có đủ chỗ sửa.")
                .footer(footer)
        });
    }

    /// Asks where, and writes a copy of the translated PDF there.
    fn pick_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(translation) = &self.document.translation else { return };
        let out_dir = translation.out_dir.clone();
        let name = copy_name(&translation.pdf);
        self.ask_where(&name, window, cx, move |_, path, window, cx| {
            let state = AppState::global(cx).read(cx);
            let backend = state.backend().clone();
            let saving = state.run(async move { backend.save_translation_copy(out_dir, path.to_string_lossy().into_owned()).await });
            cx.spawn_in(window, async move |_, cx| {
                let saved = saving.await;
                let _ = cx.update(|window, cx| match saved {
                    Ok(path) => Message::new(path).title("Đã lưu bản dịch").show(window, cx),
                    Err(why) => Message::error(why).title("Không lưu được bản dịch").show(window, cx),
                });
            })
            .detach();
        });
    }

    /// Asks where to save a file, starting beside the document.
    pub(super) fn ask_where(
        &self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        save: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let picked = cx.prompt_for_new_path(Path::new(&self.document.pdf).parent().unwrap_or(Path::new("")), Some(name));
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(path))) => save(this, path, window, cx),
                Ok(Err(error)) => Message::error(format!("Không mở được hộp thoại lưu: {error:#}")).show(window, cx),
                _ => {}
            });
        })
        .detach();
    }
}
