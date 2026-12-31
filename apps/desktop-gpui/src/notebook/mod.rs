//! The notebook: what is highlighted in every document of the library, by document.

use std::path::Path;
use std::rc::Rc;

use desktop_core::contracts::notes::Highlight;
use desktop_core::library_notes::DocNotes;
use desktop_core::recents::RecentEntry;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, EventEmitter, FontWeight, ListAlignment, ListState, ObjectFit, Role, SharedString, Subscription, Task, Window, div, img, list, px};

use crate::notes::{COLORS, ColorLabel as _, HighlightColor, Removed, boxes_of, file, in_reading_order, page_of};
use crate::page_pictures::{PagePictures, Shot};
use crate::reader::Side;
use crate::reader::geometry::{PageBox, union};
use crate::reader::notes_tab::{dot, quoted};
use crate::safe_markdown::safe_markdown;
use crate::shell::{Goal, library_title, page_header};
use crate::state::AppState;
use crate::theme::{ReaderColors, SERIF};
use crate::toasts::{self, Message};

/// Width of the picture of a highlight, in px.
const CLIP_WIDTH: f32 = 340.0;
/// Shown around the highlight, in shares of the page.
const AROUND: f32 = 0.012;
/// A few screens of them.
const MOST_CLIPS: usize = 60;

/// A window narrower than this has no room for the pictures.
const WITH_CLIPS: f32 = 1024.0;

#[derive(Clone, Debug, PartialEq)]
pub enum NotebookEvent {
    Open { pdf: String, goal: Goal },
    Library,
}

struct Document {
    notes: DocNotes,
    title: SharedString,
}

/// A line of the list: the name of a document, or one of its highlights.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Title(usize),
    Note(usize, usize),
}

pub struct Notebook {
    /// `None` until they have been read.
    documents: Option<Vec<Document>>,
    failed: Option<SharedString>,
    only: Option<String>,
    color: Option<HighlightColor>,
    rows: Vec<Row>,
    list: ListState,
    clips: Entity<PagePictures>,
    _loading: Task<()>,
    _drawn: Subscription,
}

impl EventEmitter<NotebookEvent> for Notebook {}

impl Notebook {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let clips = cx.new(|_| PagePictures::new(MOST_CLIPS));
        let drawn = cx.observe(&clips, |this: &mut Self, _, cx| {
            // Rows measured without the picture may be too low for it.
            this.list.remeasure();
            cx.notify();
        });
        let mut this = Self {
            documents: None,
            failed: None,
            only: None,
            color: None,
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.0)),
            clips,
            _loading: Task::ready(()),
            _drawn: drawn,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let loading = state.read(cx).run_after_saves(async move { Ok((backend.list_all_notes().await?, backend.list_recents().await?)) });
        self._loading = cx.spawn(async move |this, cx| {
            let loaded = loading.await;
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok((notes, library)) => {
                        let title = |notes: &DocNotes| {
                            let entry: Option<&RecentEntry> = library.iter().map(|view| &view.entry).find(|entry| entry.pdf == notes.pdf);
                            entry.map_or_else(|| file_name(&notes.pdf), library_title).into()
                        };
                        this.documents = Some(notes.into_iter().map(|notes| Document { title: title(&notes), notes }).collect());
                    }
                    Err(why) => this.failed = Some(why.into()),
                }
                this.arrange(cx);
            });
        });
    }

    fn documents(&self) -> &[Document] {
        self.documents.as_deref().unwrap_or_default()
    }

    /// Makes the rows of what passes the filters, and keeps the place in the list.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::new();
        for (d, document) in self.documents().iter().enumerate() {
            let notes = &document.notes;
            if self.only.as_ref().is_some_and(|only| *only != notes.out_dir) {
                continue;
            }
            let position = |h: &Highlight| notes.highlights.iter().position(|other| other.id == h.id);
            let shown = in_reading_order(notes.highlights.iter().filter(|h| self.color.is_none_or(|color| h.color == color)));
            let shown: Vec<Row> = shown.into_iter().filter_map(position).map(|h| Row::Note(d, h)).collect();
            if !shown.is_empty() || (notes.error.is_some() && self.color.is_none()) {
                rows.push(Row::Title(d));
                rows.extend(shown);
            }
        }
        let top = self.list.logical_scroll_top();
        self.list.splice(0..self.rows.len(), rows.len());
        self.list.scroll_to(top);
        self.rows = rows;
        cx.notify();
    }

    /// Reads the file, changes it, and writes it: the document may not be open.
    fn change(out_dir: String, why: &'static str, cx: &mut App, change: impl Fn(&mut Vec<Highlight>) + Send + Sync + 'static) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let change = std::sync::Arc::new(change);
        state.update(cx, |state, cx| {
            state.save_step(why, cx, move || {
                let (backend, out_dir, change) = (backend.clone(), out_dir.clone(), change.clone());
                async move {
                    let mut highlights = backend.load_notes(out_dir.clone()).await?.0.highlights;
                    change(&mut highlights);
                    backend.save_notes(out_dir, file(highlights)).await
                }
            });
        });
    }

    fn remove(&mut self, document: usize, note: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(notes) = self.documents.as_mut().and_then(|all| all.get_mut(document)).map(|d| &mut d.notes) else { return };
        if note >= notes.highlights.len() {
            return;
        }
        let highlight = notes.highlights.remove(note);
        let (out_dir, id) = (notes.out_dir.clone(), highlight.id.clone());
        Self::change(out_dir.clone(), "Không xóa được đoạn đánh dấu", cx, move |highlights| highlights.retain(|h| h.id != id));
        self.arrange(cx);
        let (this, removed) = (cx.weak_entity(), Removed::new(highlight, note));
        let undo = move |_: &mut Window, cx: &mut App| {
            let back = removed.clone();
            Self::change(out_dir.clone(), "Không hoàn tác được", cx, move |highlights| {
                back.put_back(highlights);
            });
            let _ = this.update(cx, |this, cx| {
                let notes = this.documents.iter_mut().flatten().map(|d| &mut d.notes).find(|notes| notes.out_dir == out_dir);
                if let Some(notes) = notes {
                    removed.put_back(&mut notes.highlights);
                }
                this.arrange(cx);
            });
            Task::ready(true)
        };
        toasts::deleted("đoạn đánh dấu", None, Rc::new(undo), window, cx);
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let documents: Vec<(String, SharedString)> = self.documents().iter().map(|d| (d.notes.out_dir.clone(), d.title.clone())).collect();
        let only = self.only.clone();
        let label = documents.iter().find(|(dir, _)| Some(dir) == only.as_ref()).map_or("Mọi bài".into(), |(_, title)| title.clone());
        let this = cx.weak_entity();
        let menu = Button::new("notes-document")
            .outline()
            .small()
            .max_w(px(384.0))
            .accessibility_label(format!("Lọc theo bài: {label}"))
            .child(div().truncate().child(label))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let all = std::iter::once((None, SharedString::from("Mọi bài"))).chain(documents.iter().map(|(dir, title)| (Some(dir.clone()), title.clone())));
                all.fold(menu.scrollable(true).max_h(px(420.0)), |menu, (dir, title)| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(title).checked(dir == only).on_click(move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.only = dir.clone();
                            this.arrange(cx);
                        });
                    }))
                })
            });
        let colors = std::iter::once(None).chain(COLORS.map(Some)).enumerate().map(|(i, color)| {
            let label = color.map_or("Mọi màu", |color| color.meaning());
            Button::new(("notebook-of", i))
                .ghost()
                .small()
                .selected(self.color == color)
                .accessibility_label(label)
                .child(h_flex().gap_1p5().children(color.map(|color| dot(color, cx))).child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.color = color;
                    this.arrange(cx);
                }))
        });
        let colors: Vec<_> = colors.collect();
        h_flex().flex_wrap().gap_3().child(menu).child(h_flex().flex_wrap().gap_1().children(colors))
    }

    fn row(&mut self, i: usize, with_clips: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let content = match self.rows.get(i) {
            Some(Row::Title(d)) => self.title(*d, cx),
            Some(Row::Note(d, h)) => self.note(*d, *h, with_clips, window, cx),
            None => return div().into_any_element(),
        };
        div().w_full().flex().justify_center().child(div().w_full().max_w(px(1200.0)).px(px(40.0)).child(content)).into_any_element()
    }

    fn title(&self, d: usize, cx: &Context<Self>) -> AnyElement {
        let Some(document) = self.documents().get(d) else { return div().into_any_element() };
        v_flex()
            .pt_4()
            .gap_2()
            .child(
                div()
                    .id(("notebook-title", d))
                    .test_support()
                    .role(Role::Heading)
                    .pb_2()
                    .border_b_2()
                    .border_color(cx.theme().foreground)
                    .font_family(SERIF)
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(document.title.clone()),
            )
            .children(document.notes.error.clone().map(|why| Alert::error(("notebook-error", d), why)))
            .into_any_element()
    }

    fn note(&mut self, d: usize, n: usize, with_clips: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(document) = self.documents.as_ref().and_then(|all| all.get(d)) else { return div().into_any_element() };
        let Some(h) = document.notes.highlights.get(n).cloned() else { return div().into_any_element() };
        let pdf = document.notes.pdf.clone();
        let file = match Side::from(h.side) {
            Side::Source => pdf.clone(),
            Side::Translation => translation_of(&pdf, &document.notes.out_dir),
        };
        let area = around(&boxes_of(&h)).filter(|_| with_clips);
        let clip = area.and_then(|area| self.clips.update(cx, |clips, cx| clips.get(Shot::part(file, page_of(&h), area, CLIP_WIDTH), window, cx)));
        let (theme, id) = (cx.theme(), SharedString::from(h.id.clone()));
        let goal = Goal { page: page_of(&h), highlight: Some(h.id.clone()) };
        let tint = ReaderColors::of(cx).highlight(h.color);
        h_flex()
            .id(id.clone())
            .test_support()
            .role(Role::ListItem)
            .items_start()
            .gap_6()
            .py_5()
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_3()
                    .child(quoted(&h, 6, cx).text_size(px(18.0)).line_height(px(30.0)))
                    .children(h.note.clone().map(|note| safe_markdown(SharedString::from(format!("note-{id}")), note)))
                    .child(
                        Button::new(SharedString::from(format!("open-{id}")))
                            .link()
                            .label(format!("Mở trang {}", h.page))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(NotebookEvent::Open { pdf: pdf.clone(), goal: goal.clone() }))),
                    ),
            )
            .children(clip.map(|clip| {
                div()
                    .relative()
                    .flex_none()
                    .w(px(CLIP_WIDTH))
                    .h(px((CLIP_WIDTH / clip.ratio).min(256.0)))
                    .rounded(px(2.0))
                    .overflow_hidden()
                    .bg(ReaderColors::of(cx).paper)
                    .child(img(clip.image).size_full().object_fit(ObjectFit::Contain))
                    .child(div().absolute().inset_0().bg(tint.opacity(0.35)))
            }))
            .child(
                Button::new(SharedString::from(format!("delete-{id}")))
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Trash))
                    .accessibility_label(format!("Xóa đoạn đánh dấu ở trang {}", h.page))
                    .tooltip("Xóa")
                    .on_click(cx.listener(move |this, _, window, cx| this.remove(d, n, window, cx))),
            )
            .into_any_element()
    }

    fn nothing(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let filtered = self.only.is_some() || self.color.is_some();
        v_flex()
            .id("notebook-empty")
            .test_support()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Chưa có đoạn nào ở đây"))
            .child(
                div()
                    .max_w(px(420.0))
                    .text_center()
                    .text_color(cx.theme().muted_foreground)
                    .child("Khi đọc, chọn một đoạn rồi đánh dấu. Đoạn đánh dấu của mọi bài nằm chung ở đây."),
            )
            .child(Button::new("notebook-back").outline().label(if filtered { "Xem mọi đoạn" } else { "Về thư viện" }).on_click(cx.listener(
                move |this, _, _, cx| {
                    if filtered {
                        (this.only, this.color) = (None, None);
                        this.arrange(cx);
                    } else {
                        cx.emit(NotebookEvent::Library);
                    }
                },
            )))
    }
}

/// The part of the page around the boxes of a highlight.
pub fn around(boxes: &[PageBox]) -> Option<PageBox> {
    let [x0, y0, x1, y1] = union(boxes)?;
    let area = [x0 - AROUND, y0 - AROUND, x1 + AROUND, y1 + AROUND].map(|v| v.clamp(0.0, 1.0));
    (area[2] > area[0] && area[3] > area[1]).then_some(area)
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn translation_of(pdf: &str, out_dir: &str) -> String {
    let stem = Path::new(pdf).file_stem().unwrap_or_default().to_string_lossy();
    Path::new(out_dir).join(format!("{stem}.vi.mono.pdf")).to_string_lossy().into_owned()
}

impl Render for Notebook {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(why) = self.failed.take() {
            cx.defer_in(window, |_, window, cx| Message::error(why).title("Không đọc được ghi chú của thư viện").show(window, cx));
        }
        let with_clips = window.viewport_size().width.as_f32() > WITH_CLIPS;
        let has_notes = !self.documents().is_empty();
        let empty = self.documents.is_some() && self.rows.is_empty();
        let rows = self.list.clone();
        v_flex()
            .id("notebook")
            .size_full()
            .child(page_header("Sổ tay").when(has_notes, |header| header.child(self.filters(cx))))
            .map(|page| {
                if empty {
                    return page.child(self.nothing(cx));
                }
                page.child(
                    div()
                        .id("notebook-list")
                        .role(Role::List)
                        .aria_label("Đoạn đánh dấu")
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(list(rows.clone(), cx.processor(move |this, i: usize, window, cx| this.row(i, with_clips, window, cx))).size_full())
                        .child(Scrollbar::vertical(&rows)),
                )
            })
    }
}

/// Gives the pictures back to the graphics card before the screen goes away.
pub fn release(notebook: &Entity<Notebook>, window: &mut Window, cx: &mut App) {
    notebook.update(cx, |notebook, cx| notebook.clips.update(cx, |clips, cx| clips.clear(window, cx)));
}
