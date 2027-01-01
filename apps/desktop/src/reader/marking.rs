//! Highlights and notes: making, changing and removing them, and lighting them on both sides.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, SharedString, Subscription, Task, Window};

use super::document::TextSelection;
use super::floating::Floating;
use super::geometry::{PageBox, union};
use super::pane::Mark;
use super::{Reader, Side};
use crate::notes::anchor::{Pages, Quote};
use crate::notes::{ColorLabel as _, Highlight, HighlightColor, LONGEST_NOTE, Notes, Status, boxes_of, page_of};
use crate::state::AppState;
use crate::theme::ReaderColors;
use crate::toasts::{self, Message};

/// A highlight that was gone to stands out this long.
const FLASH: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub(super) struct Marking {
    notes: Option<(Entity<Notes>, Subscription)>,
    /// The sentences on the other side that match a quote; `None` for the whole paragraph, also while the page is being read.
    counterparts: HashMap<Quote, Option<Vec<PageBox>>>,
    flash: Option<(String, Task<()>)>,
}

impl Marking {
    /// The pages or the map changed.
    pub fn forget_places(&mut self) {
        self.counterparts.clear();
    }
}

impl Reader {
    pub fn notes(&self) -> Option<&Entity<Notes>> {
        self.marking.notes.as_ref().map(|(notes, _)| notes)
    }

    /// The highlights of the document, none before it has a translation.
    pub fn highlights<'a>(&self, cx: &'a App) -> &'a [Highlight] {
        self.notes().map_or(&[], |notes| notes.read(cx).items())
    }

    pub(super) fn open_notes(&mut self, out_dir: &str, cx: &mut Context<Self>) {
        if self.notes().is_some_and(|notes| notes.read(cx).out_dir() == out_dir) {
            return;
        }
        let notes = cx.new(|cx| Notes::open(out_dir, cx));
        let changed = cx.observe(&notes, |_, _, cx| cx.notify());
        self.marking.notes = Some((notes, changed));
    }

    /// Why nothing can be marked now.
    pub(super) fn cannot_mark(&self, cx: &App) -> Option<SharedString> {
        match self.notes().map(|notes| notes.read(cx).status()) {
            None => Some("Dịch tài liệu để đánh dấu và ghi chú.".into()),
            Some(Status::Broken(why)) => Some(why.clone()),
            Some(_) => None,
        }
    }

    pub(super) fn files(&self, cx: &App) -> Pages {
        Pages { documents: Side::BOTH.map(|side| self.pane(side).read(cx).document().cloned()), map: self.map.clone() }
    }

    /// Marks `selection`, one highlight for each page. Gives the id of the one with the note, else of the first.
    pub(super) fn add_highlights(
        &self,
        side: Side,
        selection: TextSelection,
        color: HighlightColor,
        note: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<String, SharedString>> {
        if let Some(why) = self.cannot_mark(cx) {
            return Task::ready(Err(why));
        }
        let Some(notes) = self.notes().cloned() else { return Task::ready(Err("Chưa có bản dịch.".into())) };
        let pages = self.files(cx);
        let drafting = cx.background_spawn(async move { pages.drafts(side, &selection, color, note.as_deref()) });
        cx.spawn(async move |_, cx| {
            let drafts = drafting.await;
            let main = drafts.iter().position(|draft| draft.note.is_some()).unwrap_or_default();
            let mut ids = Vec::new();
            for draft in drafts {
                ids.push(notes.update(cx, |notes, cx| notes.add(draft, cx))?);
            }
            ids.into_iter().nth(main).ok_or_else(|| "Không có chữ nào để đánh dấu.".into())
        })
    }

    /// Recolours the highlight of the card, or marks what is selected.
    pub fn mark(&mut self, color: HighlightColor, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target().cloned() else { return };
        if self.cannot_mark(cx).is_some() {
            return;
        }
        self.last_color = color;
        cx.notify();
        if let (Some(id), Some(notes)) = (&target.highlight, self.notes().cloned()) {
            if let Err(why) = notes.update(cx, |notes, cx| notes.set_color(id, color, cx)) {
                Message::error(why).show(window, cx);
            }
            return;
        }
        let from_bar = self.has_bar();
        let marking = self.add_highlights(target.side, target.selection, color, None, cx);
        if from_bar {
            self.drop_selection(cx);
            self.close_floating(window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let marked = marking.await;
            let _ = this.update_in(cx, |this, window, cx| match marked {
                Ok(id) if from_bar => this.say_marked(id, color, window, cx),
                Ok(id) => this.tie_card_to(id, target.paragraph.as_deref(), cx),
                Err(why) => Message::error(why).title("Không đánh dấu được").show(window, cx),
            });
        })
        .detach();
    }

    fn say_marked(&self, id: String, color: HighlightColor, window: &mut Window, cx: &mut Context<Self>) {
        let reader = cx.weak_entity();
        Message::new(color.meaning())
            .title("Đã đánh dấu")
            .scope(self.document.pdf.clone())
            .action("Thêm ghi chú", move |window, cx| {
                let _ = reader.update(cx, |this, cx| this.edit_note_of(&id, window, cx));
            })
            .show(window, cx);
    }

    /// The card shows the highlight just made for it, unless it shows something else by now.
    fn tie_card_to(&mut self, id: String, paragraph: Option<&str>, cx: &mut Context<Self>) {
        if let Some(Floating::Card(target) | Floating::Explain(target)) = &mut self.floating
            && target.highlight.is_none()
            && target.paragraph.as_deref() == paragraph
        {
            target.highlight = Some(id);
            cx.notify();
        }
    }

    /// Opens the card on what is selected, or uses the open one, with the caret in the note.
    pub fn write_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target().cloned() else { return };
        if self.cannot_mark(cx).is_some() || self.explanation.is_some() {
            return;
        }
        if self.has_bar() {
            self.open_card(target, window, cx);
        }
        if self.writing {
            return;
        }
        self.writing = true;
        self.note_error = None;
        self.note.update(cx, |note, cx| {
            let end = note.value().len();
            note.set_selected_range(end..end, cx);
            note.focus(window, cx);
        });
        cx.notify();
    }

    /// Back to the card without the change.
    pub(super) fn leave_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.writing = false;
        self.note_error = None;
        self.note.update(cx, |note, cx| note.set_value(self.saved_note.clone(), window, cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Saves the note on the highlight of the card. What has none is marked first.
    pub fn save_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Floating::Card(target)) = self.floating.clone().filter(|_| self.writing) else { return };
        let text = self.note.read(cx).value().trim().to_owned();
        if text.chars().count() > LONGEST_NOTE {
            self.note_error = Some(format!("Ghi chú dài tối đa {LONGEST_NOTE} ký tự.").into());
            cx.notify();
            return;
        }
        let saving = match (&target.highlight, self.notes().cloned()) {
            (Some(id), Some(notes)) => Task::ready(notes.update(cx, |notes, cx| notes.set_note(id, &text, cx)).map(|()| id.clone())),
            _ => self.add_highlights(target.side, target.selection, self.last_color, Some(text.clone()), cx),
        };
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let _ = this.update_in(cx, |this, window, cx| match saved {
                Ok(id) => {
                    this.tie_card_to(id, target.paragraph.as_deref(), cx);
                    this.saved_note = text;
                    this.leave_note(window, cx);
                }
                Err(why) => {
                    this.note_error = Some(why);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Removes a highlight, with a toast that brings it back.
    pub fn unmark(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(notes) = self.notes().cloned() else { return };
        let Some(removed) = notes.update(cx, |notes, cx| notes.remove(id, cx)) else { return };
        if let Some(target) = self.target_mut().filter(|target| target.highlight.as_deref() == Some(id)) {
            target.highlight = None;
            let left = target.paragraph.is_some();
            self.saved_note.clear();
            self.leave_note(window, cx);
            if !left {
                self.close_floating(window, cx);
            }
        }
        let undo = move |_: &mut Window, cx: &mut App| Task::ready(notes.update(cx, |notes, cx| notes.bring_back(&removed, cx)));
        toasts::deleted("đoạn đánh dấu", Some(self.document.pdf.clone().into()), Rc::new(undo), window, cx);
    }

    /// Goes to a highlight, which stands out for a moment.
    pub fn go_to_highlight(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(highlight) = self.notes().and_then(|notes| notes.read(cx).get(id).cloned()) else { return };
        let (side, page) = (Side::from(highlight.side), page_of(&highlight));
        if self.solo().is_some_and(|shown| shown != side) {
            self.show_side(Some(side), cx);
        }
        self.go_to_page(page, cx);
        if let Some(area) = union(&boxes_of(&highlight)) {
            self.bring_box_into_view(side, page, area, cx);
        }
        if let Some(paragraph) = self.map.get(&highlight.paragraph_id).cloned() {
            self.bring_into_view(&paragraph, side.other(), cx);
        }
        self.flash(highlight.id, cx);
    }

    /// Goes to a paragraph and shows it for a moment, on both sides.
    pub fn go_to_paragraph(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(paragraph) = self.map.get(id).cloned() else { return };
        self.go_to_page(paragraph.page, cx);
        for side in Side::BOTH {
            self.bring_into_view(&paragraph, side, cx);
        }
        self.flash(paragraph.id, cx);
    }

    /// The paragraph that is shown for a moment.
    pub(super) fn flashed(&self) -> Option<&str> {
        self.marking.flash.as_ref().map(|(id, _)| id.as_str())
    }

    fn flash(&mut self, id: String, cx: &mut Context<Self>) {
        let over = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FLASH).await;
            let _ = this.update(cx, |this, cx| {
                this.marking.flash = None;
                cx.notify();
            });
        });
        self.marking.flash = Some((id, over));
        cx.notify();
    }

    /// Goes to a highlight and opens its card with the caret in the note.
    pub fn edit_note_of(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(highlight) = self.notes().and_then(|notes| notes.read(cx).get(id).cloned()) else { return };
        self.go_to_highlight(id, cx);
        self.open_highlight(&highlight, window, cx);
        self.write_note(window, cx);
    }

    /// Where the words of `quote` are on the other side; the whole paragraph while that is not known.
    pub(super) fn counterpart(&mut self, quote: Quote, cx: &mut Context<Self>) -> Vec<PageBox> {
        let whole = |this: &Self, cx: &App| this.map.get(&quote.paragraph).map(|p| this.shown_boxes(p, quote.side.other(), cx)).unwrap_or_default();
        match self.marking.counterparts.get(&quote) {
            Some(Some(boxes)) => return boxes.clone(),
            Some(None) => return whole(self, cx),
            None => {}
        }
        let boxes = whole(self, cx);
        self.marking.counterparts.insert(quote.clone(), None);
        let (pages, asked) = (self.files(cx), quote.clone());
        let finding = cx.background_spawn(async move { pages.counterpart(&asked) });
        cx.spawn(async move |this, cx| {
            let found = finding.await;
            let _ = this.update(cx, |this, cx| {
                // Forgotten meanwhile: found in pages that are gone.
                if let Some(known) = this.marking.counterparts.get_mut(&quote)
                    && found.is_some()
                {
                    *known = found;
                    cx.notify();
                }
            });
        })
        .detach();
        boxes
    }

    /// The coloured areas of the highlights near what is in view, for each side. The other side shows the matching sentences faintly.
    pub(super) fn highlight_marks(&mut self, colors: &ReaderColors, cx: &mut Context<Self>) -> [Vec<Mark>; 2] {
        let mut marks: [Vec<Mark>; 2] = Default::default();
        let Some(notes) = self.notes().cloned() else { return marks };
        let in_view = Side::BOTH.map(|side| {
            let pane = self.pane(side).read(cx);
            pane.layout().visible(pane.scroll_top())
        });
        let near: Vec<Highlight> =
            notes.read(cx).items().iter().filter(|h| in_view.iter().any(|pages| pages.contains(&page_of(h)))).cloned().collect();
        for h in near {
            let side = Side::from(h.side);
            let color = colors.highlight(h.color);
            let color = if self.marking.flash.as_ref().is_some_and(|(id, _)| *id == h.id) { color.alpha((color.a * 2.0).min(1.0)) } else { color };
            let page = page_of(&h);
            marks[side.index()].push(Mark { page, boxes: boxes_of(&h), color, uncertain: h.needs_review == Some(true) });
            if let Some(paragraph) = self.map.get(&h.paragraph_id) {
                let page = paragraph.page;
                let boxes = self.counterpart(Quote { side, paragraph: h.paragraph_id, text: h.text, offset: h.offset }, cx);
                marks[side.other().index()].push(Mark { page, boxes, color: color.opacity(0.45), uncertain: false });
            }
        }
        marks
    }

    /// After the translation changed: finds the highlights in the new pages. `old` is the map before.
    pub(super) fn follow_highlights(&mut self, old: std::sync::Arc<super::ParagraphMap>, cx: &mut Context<Self>) {
        let Some(notes) = self.notes().cloned() else { return };
        let before = notes.read(cx).items().to_vec();
        if before.is_empty() || self.map.is_empty() {
            return;
        }
        let (pages, items) = (self.files(cx), before.clone());
        let following = cx.background_spawn(async move { pages.follow(&items, Some(&old)) });
        cx.spawn(async move |_, cx| {
            let moved = following.await;
            notes.update(cx, |notes, cx| {
                // Marked or removed something meanwhile: that must not be lost.
                if notes.items() == before {
                    notes.move_to(moved, cx);
                }
            });
        })
        .detach();
    }

    /// Whether the user has been told something that is only said once.
    pub(super) fn was_told(&self, what: &str, cx: &App) -> bool {
        AppState::global(cx).read(cx).settings().hints_seen.iter().any(|seen| seen == what)
    }

    pub(super) fn told(&self, what: &str, cx: &mut Context<Self>) {
        if !self.was_told(what, cx) {
            AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.hints_seen.push(what.into())));
        }
    }
}
