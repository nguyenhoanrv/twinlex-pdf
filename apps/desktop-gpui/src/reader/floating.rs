//! The bar over selected text, and the card of a paragraph or a highlight.

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ClipboardItem, Context, Entity, FontWeight, Pixels, Point, SharedString, Window, anchored, deferred, div, point, px};

use super::geometry::{ScreenRect, union};
use super::paragraph_map::Paragraph;
use super::{Reader, Side};
use super::document::{SelectedPart, TextSelection};
use super::layout::PagePoint;
use crate::actions::hint;
use crate::edits::dialog::term_list;
use crate::edits::guard::readable;
use crate::notes::anchor::Quote;
use crate::notes::text::clean;
use crate::notes::{COLORS, ColorLabel as _, Highlight, HighlightColor, boxes_of, page_of};
use crate::safe_markdown::safe_markdown;
use crate::theme::{ReaderColors, SERIF};

const CARD_WIDTH: f32 = 420.0;
const CARD_HEIGHT: f32 = 520.0;
const CARD_MIN_HEIGHT: f32 = 300.0;
const SELECTION_BAR_HEIGHT: f32 = 44.0;

/// Said once: that a paragraph can be clicked.
pub(super) const CLICK_HINT: &str = "paragraph";

/// Between a card or bar and the text it belongs to, and to the edge of the window.
const SPACE: f32 = 8.0;

/// What the floating card or bar works on.
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub side: Side,
    pub page: usize,
    pub paragraph: Option<String>,
    pub highlight: Option<String>,
    /// What a new highlight covers.
    pub selection: TextSelection,
    /// The selected words in their paragraph, once they are found there.
    pub quote: Option<Quote>,
}

#[derive(Clone, Debug)]
pub(super) enum Floating {
    /// Over text the user selected.
    Bar(Target),
    /// The card of a paragraph or a highlight.
    Card(Target),
    /// What the assistant says about it, which `Reader::explanation` holds.
    Explain(Target),
}

impl Reader {
    /// The paragraph lit in both panes: the one of the card, else the one that was just gone to or is under the pointer.
    pub fn linked(&self) -> Option<&str> {
        let flashed = self.flashed().filter(|id| self.map.get(id).is_some());
        self.active().or(flashed).or(self.hovered.as_deref())
    }

    pub(super) fn active(&self) -> Option<&str> {
        match self.floating.as_ref()? {
            Floating::Bar(target) | Floating::Card(target) | Floating::Explain(target) => target.paragraph.as_deref(),
        }
    }

    pub fn card_paragraph(&self) -> Option<&str> {
        match self.floating.as_ref()? {
            Floating::Card(target) => target.paragraph.as_deref(),
            Floating::Bar(_) | Floating::Explain(_) => None,
        }
    }

    pub fn has_bar(&self) -> bool {
        matches!(self.floating, Some(Floating::Bar(_)))
    }

    pub fn note(&self) -> &Entity<TextareaState> {
        &self.note
    }

    /// A click opens the card of the paragraph under it, or of the highlight, and shows the other side of the paragraph.
    pub fn clicked(&mut self, side: Side, at: PagePoint, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_held(cx) {
            return;
        }
        let paragraph = self.paragraph_at(side, at, cx).cloned();
        let highlight = self.notes().zip(self.fractions(side, at, cx)).and_then(|(notes, (x, y))| {
            let notes = notes.read(cx);
            // The mark may have been made on the other side.
            let whole = || paragraph.as_ref().and_then(|p| notes.of_paragraph(&p.id, |side| p.text(side).chars().count()));
            notes.hit(side, at.page, x, y).or_else(whole).map(|h| h.id.clone())
        });
        if paragraph.is_none() && highlight.is_none() {
            self.close_floating(window, cx);
            return;
        }
        self.told(CLICK_HINT, cx);
        let selection = paragraph.as_ref().map(|p| self.whole(p, side, cx)).unwrap_or_default();
        if let Some(paragraph) = &paragraph {
            self.bring_into_view(paragraph, side.other(), cx);
        }
        let target = Target { side, page: at.page, paragraph: paragraph.as_ref().map(|p| p.id.clone()), highlight, selection, quote: None };
        self.open_card(target, window, cx);
        if let Some(paragraph) = paragraph {
            self.fit_to_lines(&paragraph, side, cx);
        }
    }

    /// The card of a highlight, wherever it is.
    pub(super) fn open_highlight(&mut self, highlight: &Highlight, window: &mut Window, cx: &mut Context<Self>) {
        let side = Side::from(highlight.side);
        let paragraph = self.map.get(&highlight.paragraph_id).cloned();
        let selection = paragraph.as_ref().map(|p| self.whole(p, side, cx)).unwrap_or_default();
        let target = Target {
            side,
            page: page_of(highlight),
            paragraph: paragraph.map(|p| p.id),
            highlight: Some(highlight.id.clone()),
            selection,
            quote: None,
        };
        self.open_card(target, window, cx);
    }

    /// The card of a paragraph of the translation.
    pub fn open_paragraph(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(paragraph) = self.map.get(id).cloned().filter(|_| !self.is_held(cx)) else { return };
        let side = Side::Translation;
        let highlight = self.notes().and_then(|notes| {
            let notes = notes.read(cx);
            notes.of_paragraph(id, |side| paragraph.text(side).chars().count()).map(|h| h.id.clone())
        });
        let selection = self.whole(&paragraph, side, cx);
        let target = Target { side, page: paragraph.page, paragraph: Some(id.into()), highlight, selection, quote: None };
        self.open_card(target, window, cx);
        self.fit_to_lines(&paragraph, side, cx);
    }

    /// Narrows what the card would highlight from the box of the paragraph to its lines of text, once they are read.
    fn fit_to_lines(&self, paragraph: &Paragraph, side: Side, cx: &mut Context<Self>) {
        let Some(document) = self.pane(side).read(cx).document().cloned() else {
            return;
        };
        let (page, boxes, id) = (paragraph.page, self.shown_boxes(paragraph, side, cx), paragraph.id.clone());
        let reading = cx.background_spawn(async move { document.lines_in(page, &boxes) });
        cx.spawn(async move |this, cx| {
            let lines = match reading.await {
                Ok(lines) if !lines.is_empty() => lines,
                // Scanned text has no lines; the box stays.
                Ok(_) => return,
                Err(error) => {
                    eprintln!("page {}: cannot read the lines of a paragraph: {error:#}", page + 1);
                    return;
                }
            };
            // Fails only when the window is gone.
            let _ = this.update(cx, |this, _| {
                if let Some(Floating::Card(target)) = &mut this.floating
                    && target.side == side
                    && target.paragraph.as_ref() == Some(&id)
                {
                    // The words stay those of the map, which knows no line breaks.
                    if let ([part], [lines]) = (target.selection.parts.as_mut_slice(), lines.parts.as_slice()) {
                        part.boxes.clone_from(&lines.boxes);
                    }
                }
            });
        })
        .detach();
    }

    /// A paragraph as if all of it had been selected.
    fn whole(&self, paragraph: &Paragraph, side: Side, cx: &App) -> TextSelection {
        let part = SelectedPart { page: paragraph.page, boxes: self.shown_boxes(paragraph, side, cx), text: paragraph.text(side).to_owned() };
        TextSelection { parts: vec![part] }
    }

    fn highlight_of(&self, target: &Target, cx: &App) -> Option<Highlight> {
        self.notes()?.read(cx).get(target.highlight.as_ref()?).cloned()
    }

    pub(super) fn open_card(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        self.saved_note = self.highlight_of(&target, cx).and_then(|h| h.note).unwrap_or_default();
        self.writing = false;
        self.explanation = None;
        self.note_error = None;
        self.note.update(cx, |note, cx| note.set_value(self.saved_note.clone(), window, cx));
        self.floating = Some(Floating::Card(target));
        cx.notify();
    }

    pub(super) fn selected(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_held(cx) {
            return;
        }
        let pane = self.pane(side).read(cx);
        let selection = pane.selection().clone();
        let Some(page) = selection.parts.last().filter(|_| !selection.is_empty()).map(|part| part.page) else {
            self.close_floating(window, cx);
            return;
        };
        let parts: Vec<_> =
            selection.parts.iter().map(|part| (part.page, self.info_rotation(side, part.page, cx), part.boxes.clone())).collect();
        let paragraph = self.map.holding(side, &parts).cloned();
        if let Some(paragraph) = &paragraph {
            self.bring_into_view(paragraph, side.other(), cx);
        }
        self.find_words(side, selection.clone(), cx);
        self.floating = Some(Floating::Bar(Target { side, page, paragraph: paragraph.map(|p| p.id), highlight: None, selection, quote: None }));
        cx.notify();
    }

    /// Finds the selected words in their paragraph, for the other side to light the matching sentences only.
    fn find_words(&self, side: Side, selection: TextSelection, cx: &mut Context<Self>) {
        if selection.parts.len() != 1 {
            return;
        }
        let (pages, asked) = (self.files(cx), selection.clone());
        let finding = cx.background_spawn(async move { pages.drafts(side, &asked, HighlightColor::Yellow, None).pop() });
        cx.spawn(async move |this, cx| {
            let Some(found) = finding.await.filter(|draft| draft.offset >= 0) else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(Floating::Bar(target)) = &mut this.floating
                    && target.selection == selection
                {
                    target.quote = Some(Quote { side, paragraph: found.paragraph, text: found.text, offset: found.offset });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A note with text that is not saved yet keeps the card open.
    pub(super) fn is_writing(&self, cx: &App) -> bool {
        self.writing && matches!(self.floating, Some(Floating::Card(_))) && self.note.read(cx).value().as_ref() != self.saved_note
    }

    /// The card stays until the user closes it: a click or a scroll must not lose what is written in it, or what the assistant wrote.
    pub(super) fn is_held(&self, cx: &App) -> bool {
        self.is_writing(cx) || matches!(self.floating, Some(Floating::Explain(_)))
    }

    pub(super) fn close_floating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.writing = false;
        self.explanation = None;
        if self.floating.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn drop_selection(&self, cx: &mut Context<Self>) {
        for pane in &self.panes {
            pane.update(cx, |pane, cx| pane.clear_selection(cx));
        }
    }

    pub(super) fn target(&self) -> Option<&Target> {
        match self.floating.as_ref()? {
            Floating::Bar(target) | Floating::Card(target) | Floating::Explain(target) => Some(target),
        }
    }

    pub(super) fn target_mut(&mut self) -> Option<&mut Target> {
        match self.floating.as_mut()? {
            Floating::Bar(target) | Floating::Card(target) | Floating::Explain(target) => Some(target),
        }
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        let selected = Side::BOTH.iter().map(|side| self.pane(*side).read(cx).selection()).find(|s| !s.is_empty()).map(TextSelection::text);
        let text = selected.or_else(|| match self.floating.as_ref()? {
            Floating::Bar(target) | Floating::Card(target) | Floating::Explain(target) => Some(target.selection.text()),
        });
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn swatches(&self, marked: Option<HighlightColor>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = ReaderColors::of(cx);
        let blocked = self.cannot_mark(cx);
        let ring = marked.unwrap_or(self.last_color);
        div().flex().gap(px(2.0)).children(COLORS.map(|color| {
            let hint = if let Some(why) = &blocked {
                why.to_string()
            } else if color == self.last_color { format!("{} (H)", color.meaning()) } else { color.meaning().to_owned() };
            Button::new(("mark", color as usize))
                .ghost()
                .small()
                .tooltip(hint)
                .accessibility_label(format!("Highlight {}: {}", color.name(), color.meaning()))
                .selected(marked == Some(color))
                .disabled(blocked.is_some())
                .child(
                    div()
                        .size(px(16.0))
                        .rounded_full()
                        .bg(colors.highlight(color).opacity(1.0))
                        .border_color(cx.theme().foreground)
                        .when(color == ring, |this| this.border_2()),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.mark(color, window, cx)))
        }))
    }

    pub(super) fn bar(&self, target: &Target, cx: &mut Context<Self>) -> Option<AnyElement> {
        let part = target.selection.parts.last()?;
        let area = self.pane(target.side).read(cx).on_screen(part.page, union(&part.boxes)?)?;
        let (at, anchor, _) = self.beside(area, target.side, SELECTION_BAR_HEIGHT, cx);
        let content = div()
            .id("selection-bar")
            .occlude()
            .flex()
            .items_center()
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_lg()
            .child(self.swatches(None, cx))
            .child(
                Button::new("bar-note")
                    .ghost()
                    .small()
                    .label("Ghi chú")
                    .disabled(self.cannot_mark(cx).is_some())
                    .tooltip(self.cannot_mark(cx).unwrap_or_else(|| "Đánh dấu và viết ghi chú (N)".into()))
                    .on_click(cx.listener(|this, _, window, cx| this.write_note(window, cx))),
            )
            .child(self.explain_button("bar-explain", cx))
            .child(self.ask_button("bar-ask", cx))
            .children(self.bar_edit(target, cx))
            .child(Button::new("bar-copy").ghost().small().icon(IconName::Copy).label("Sao chép").on_click(cx.listener(
                |this, _, window, cx| {
                    this.copy(cx);
                    this.close_floating(window, cx);
                },
            )));
        Some(Self::float(at, anchor, content))
    }

    /// Editing from selected text needs it to be the translation of one paragraph.
    fn bar_edit(&self, target: &Target, cx: &mut Context<Self>) -> Option<Button> {
        let of_one = target.side == Side::Translation && target.selection.parts.len() == 1;
        let id = target.paragraph.as_deref().filter(|_| of_one)?;
        Some(self.edit_button("bar-edit", id, cx))
    }

    pub(super) fn card(&self, target: &Target, cx: &mut Context<Self>) -> Option<AnyElement> {
        let paragraph = target.paragraph.as_ref().and_then(|id| self.map.get(id));
        let highlight = self.highlight_of(target, cx);
        let boxes = match (paragraph, &highlight) {
            (Some(p), _) => self.shown_boxes(p, target.side, cx),
            (None, Some(h)) => boxes_of(h),
            (None, None) => target.selection.parts.last()?.boxes.clone(),
        };
        let area = self.pane(target.side).read(cx).on_screen(target.page, union(&boxes)?)?;
        let (translation, original) = match (paragraph, &highlight) {
            (Some(p), _) => (self.current_text(p, cx), clean(&p.source)),
            (None, Some(h)) => (h.text.clone(), String::new()),
            (None, None) => (clean(&target.selection.text()), String::new()),
        };
        let (id, note) = highlight.as_ref().map(|h| (h.id.clone(), h.note.clone())).unzip();
        let note = note.flatten().filter(|_| !self.writing);
        let has_note = note.is_some();
        let marked = highlight.map(|h| h.color);
        let blocked = self.cannot_mark(cx);
        let edits = paragraph.zip(self.edits()).map(|(p, edits)| (p, edits.read(cx)));
        let terms = edits.map(|(p, edits)| edits.terms_in(p)).filter(|terms| !terms.is_empty());
        let edited = edits.and_then(|(p, edits)| edits.edit_of(p)).is_some();
        let refused = edits.and_then(|(p, edits)| Some((p.clone(), edits.refusal(p)?, readable(&edits.edit_of(p)?.translation))));
        let edit = paragraph.map(|p| self.edit_button("card-edit", &p.id, cx));
        let copied = translation.clone();
        let muted = cx.theme().muted_foreground;
        let label = |text: &'static str| div().text_size(px(12.0)).text_color(muted).child(text);
        let content = div()
            .id("paragraph-card")
            .test_support()
            .key_context("Card")
            .occlude()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label("Bản dịch"))
                    .child(div().text_size(px(12.0)).text_color(muted).child(format!("Trang {}", target.page + 1)))
                    .child(
                        div()
                            .flex()
                            .child(
                                Button::new("card-copy")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Copy)
                                    .tooltip("Sao chép bản dịch")
                                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))),
                            )
                            .child(
                                Button::new("card-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .tooltip("Đóng (Esc)")
                                    .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .id("card-text")
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .flex_shrink(1.0)
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(refused.as_ref().map(|refused| self.refusal(refused, cx)))
                    .child(div().font_family(SERIF).text_size(px(16.0)).line_height(px(25.0)).child(Label::new(translation).selectable(true)))
                    .when(edited && refused.is_none(), |card| card.child(label("Bạn đã sửa đoạn này.")))
                    .children(terms.map(|terms| term_list(&terms, cx)))
                    .children(note.map(|note| {
                        div().rounded(cx.theme().radius).bg(cx.theme().muted).px(px(12.0)).py(px(8.0)).child(safe_markdown("card-note", note))
                    }))
                    .when(!original.is_empty(), |this| {
                        this.child(label("Bản gốc")).child(div().font_family(SERIF).line_height(px(21.0)).text_color(muted).child(Label::new(original).selectable(true)))
                    }),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(self.swatches(marked, cx))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(12.0)).text_color(muted).children(marked.map(|color| color.meaning())))
                    .when(!self.writing, |row| {
                        row.child(
                            Button::new("card-write")
                                .ghost()
                                .small()
                                .label(if has_note { "Sửa ghi chú" } else { "Ghi chú" })
                                .disabled(blocked.is_some())
                                .tooltip(blocked.unwrap_or_else(|| "Ghi chú (N)".into()))
                                .on_click(cx.listener(|this, _, window, cx| this.write_note(window, cx))),
                        )
                    })
                    .children(id.map(|id| {
                        Button::new("card-unmark")
                            .ghost()
                            .small()
                            .icon(IconName::Delete)
                            .accessibility_label("Bỏ đánh dấu")
                            .tooltip("Bỏ đánh dấu")
                            .on_click(cx.listener(move |this, _, window, cx| this.unmark(&id, window, cx)))
                    })),
            )
            .when(!self.writing, |card| {
                let of_paragraph = edit.map(|edit| (self.explain_button("card-explain", cx), self.ask_button("card-ask", cx), edit));
                card.children(of_paragraph.map(|(explain, ask, edit)| {
                    // Words picked in the card above are what the buttons are about.
                    h_flex().flex_none().gap_1().flex_wrap().child(explain).child(ask).child(edit).keep_text_selection("card-actions")
                }))
            })
            .when(self.writing, |card| card.child(self.note_form(cx)));
        Some(self.place_card(area, target.side, content, cx))
    }

    /// Puts a card beside `area`.
    pub(super) fn place_card(&self, area: ScreenRect, side: Side, card: impl IntoElement + Styled, cx: &App) -> AnyElement {
        let card = card
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_lg();
        // A narrow window has no room beside the text: the card is a drawer at the bottom.
        if self.narrow {
            let height = (self.area.size.height.as_f32() * 0.7).min(CARD_HEIGHT);
            let drawer = div().absolute().left_0().right_0().bottom_0().child(card.w_full().max_h(px(height)));
            return deferred(drawer).with_priority(1).into_any_element();
        }
        let (at, anchor, height) = self.beside(area, side, CARD_HEIGHT, cx);
        Self::float(at, anchor, card.w(px(CARD_WIDTH)).max_h(px(height)))
    }

    fn edit_button(&self, id: &'static str, paragraph: &str, cx: &mut Context<Self>) -> Button {
        let (locked, paragraph) = (self.edits_locked(cx), paragraph.to_owned());
        Button::new(id)
            .ghost()
            .small()
            .icon(Icon::new(IconName::Pencil))
            .label("Sửa bản dịch")
            .disabled(locked.is_some())
            .when_some(locked, |button, why| button.tooltip(why))
            .on_click(cx.listener(move |this, _, window, cx| this.edit_paragraph(&paragraph, window, cx)))
    }

    /// Why the core did not take the edit of the paragraph, and what to do about it.
    fn refusal(&self, (paragraph, why, attempt): &(Paragraph, String, String), cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, dropped, locked) = (paragraph.id.clone(), paragraph.clone(), self.edits_locked(cx).is_some());
        v_flex()
            .id("card-refused")
            .test_support()
            .gap_2()
            .p_3()
            .text_sm()
            .rounded(cx.theme().radius)
            .bg(cx.theme().danger.opacity(0.1))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().danger).child("Chỗ sửa bị từ chối"))
            .child(format!("Lý do: {why}. Trang đang hiện bản máy dịch."))
            .child(div().text_color(cx.theme().muted_foreground).child(format!("Bản bạn đã sửa: {attempt}")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("refused-fix")
                            .primary()
                            .small()
                            .label("Sửa lại")
                            .disabled(locked)
                            .on_click(cx.listener(move |this, _, window, cx| this.edit_paragraph(&id, window, cx))),
                    )
                    .child(
                        Button::new("refused-drop")
                            .ghost()
                            .small()
                            .label("Bỏ chỗ sửa")
                            .disabled(locked)
                            .on_click(cx.listener(move |this, _, window, cx| this.drop_edit(&dropped, window, cx))),
                    ),
            )
    }

    fn note_form(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let error: Option<SharedString> = self.note_error.clone();
        v_flex()
            .flex_none()
            .gap_2()
            .child(Textarea::new(&self.note).aria_label("Ghi chú của bạn").h(px(96.0)))
            .children(error.map(|why| div().id("note-error").test_support().text_size(px(12.0)).text_color(cx.theme().danger).child(why)))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new("card-cancel").outline().small().label("Hủy").on_click(cx.listener(|this, _, window, cx| this.leave_note(window, cx))))
                    .child(
                        Button::new("card-save")
                            .primary()
                            .small()
                            .label("Lưu ghi chú")
                            .tooltip(hint("Lưu", &["⌘", "Enter"]))
                            .on_click(cx.listener(|this, _, window, cx| this.save_note(window, cx))),
                    ),
            )
    }

    /// Where something `wanted` high goes so that it does not cover `area`: under it, or above when only that side has room. Returns the
    /// corner it hangs on and the height it may take.
    fn beside(&self, area: ScreenRect, side: Side, wanted: f32, cx: &App) -> (Point<Pixels>, Anchor, f32) {
        let pane = self.pane(side).read(cx).bounds();
        let (top, bottom) = (pane.top().as_f32(), pane.bottom().as_f32());
        let (above, below) = (area.top.clamp(top, bottom), area.bottom.clamp(top, bottom));
        let (over, under) = (above - top - 2.0 * SPACE, bottom - below - 2.0 * SPACE);
        // A paragraph that fills the pane leaves no room: then the card covers part of it.
        let height = over.max(under).clamp(wanted.min(CARD_MIN_HEIGHT), wanted);
        if under >= wanted || under >= over {
            (point(px(area.left), px(below + SPACE)), Anchor::TopLeft, height)
        } else {
            (point(px(area.left), px(above - SPACE)), Anchor::BottomLeft, height)
        }
    }

    /// Always inside the window, over everything else.
    fn float(at: Point<Pixels>, anchor: Anchor, content: impl IntoElement) -> AnyElement {
        deferred(anchored().anchor(anchor).position(at).snap_to_window_with_margin(px(SPACE)).child(content)).with_priority(1).into_any_element()
    }
}
