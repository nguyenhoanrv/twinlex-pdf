//! The bar over selected text, and the card of a paragraph or a highlight.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _};
use gpui_kit::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ClipboardItem, Context, Entity, Pixels, Point, Window, anchored, deferred, div, point, px};

use super::geometry::{ScreenRect, union};
use super::highlights::{Highlight, HighlightColor};
use super::paragraph_map::Paragraph;
use super::{Reader, Side};
use super::document::TextSelection;
use super::layout::PagePoint;
use crate::actions::hint;
use crate::theme::{ReaderColors, SERIF};

const CARD_WIDTH: f32 = 420.0;
const CARD_HEIGHT: f32 = 520.0;
const CARD_MIN_HEIGHT: f32 = 300.0;
const SELECTION_BAR_HEIGHT: f32 = 44.0;

/// Between a card or bar and the text it belongs to, and to the edge of the window.
const SPACE: f32 = 8.0;

/// What the floating card or bar works on.
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub side: Side,
    page: usize,
    pub paragraph: Option<String>,
    highlight: Option<u64>,
    /// What a new highlight covers.
    selection: TextSelection,
}

#[derive(Clone, Debug)]
pub(super) enum Floating {
    /// Over text the user selected.
    Bar(Target),
    /// The card of a paragraph or a highlight.
    Card(Target),
}

impl Reader {
    /// The paragraph lit in both panes: the one of the card, else the one under the pointer.
    pub fn linked(&self) -> Option<&str> {
        self.active().or(self.hovered.as_deref())
    }

    pub(super) fn active(&self) -> Option<&str> {
        match self.floating.as_ref()? {
            Floating::Bar(target) | Floating::Card(target) => target.paragraph.as_deref(),
        }
    }

    pub fn card_paragraph(&self) -> Option<&str> {
        match self.floating.as_ref()? {
            Floating::Card(target) => target.paragraph.as_deref(),
            Floating::Bar(_) => None,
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
        if self.is_writing(cx) {
            return;
        }
        let paragraph = self.paragraph_at(side, at, cx).cloned();
        let highlight = self.fractions(side, at, cx).and_then(|(x, y)| self.highlights.hit(side, at.page, x, y)).map(|h| h.id);
        if paragraph.is_none() && highlight.is_none() {
            self.close_floating(window, cx);
            return;
        }
        let selection = paragraph.as_ref().map(|p| self.whole(p, side, cx)).unwrap_or_default();
        if let Some(paragraph) = &paragraph {
            self.bring_into_view(paragraph, side.other(), cx);
        }
        let target = Target { side, page: at.page, paragraph: paragraph.as_ref().map(|p| p.id.clone()), highlight, selection };
        self.open_card(target, window, cx);
        if let Some(paragraph) = paragraph {
            self.fit_to_lines(&paragraph, side, cx);
        }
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
                    target.selection.parts = lines.parts;
                }
            });
        })
        .detach();
    }

    /// A paragraph as if all of it had been selected.
    fn whole(&self, paragraph: &Paragraph, side: Side, cx: &App) -> TextSelection {
        TextSelection { text: paragraph.text(side).to_owned(), parts: vec![(paragraph.page, self.shown_boxes(paragraph, side, cx))] }
    }

    pub(super) fn open_card(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        self.saved_note = target.highlight.and_then(|id| self.highlights.get(id)).map(|h| h.note.clone()).unwrap_or_default();
        self.note.update(cx, |note, cx| note.set_value(self.saved_note.clone(), window, cx));
        self.floating = Some(Floating::Card(target));
        cx.notify();
    }

    pub(super) fn selected(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_writing(cx) {
            return;
        }
        let pane = self.pane(side).read(cx);
        let selection = pane.selection().clone();
        let Some((page, _)) = selection.parts.last().filter(|_| !selection.is_empty()) else {
            self.close_floating(window, cx);
            return;
        };
        let page = *page;
        let parts: Vec<_> =
            selection.parts.iter().map(|(page, boxes)| (*page, self.info_rotation(side, *page, cx), boxes.clone())).collect();
        let paragraph = self.map.holding(side, &parts).cloned();
        if let Some(paragraph) = &paragraph {
            self.bring_into_view(paragraph, side.other(), cx);
        }
        self.floating = Some(Floating::Bar(Target { side, page, paragraph: paragraph.map(|p| p.id), highlight: None, selection }));
        cx.notify();
    }

    /// A note with text that is not saved yet, or the caret in it, keeps the card open.
    pub(super) fn is_writing(&self, cx: &App) -> bool {
        matches!(self.floating, Some(Floating::Card(_))) && self.note.read(cx).value().as_ref() != self.saved_note
    }

    pub(super) fn close_floating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn target_mut(&mut self) -> Option<&mut Target> {
        match self.floating.as_mut()? {
            Floating::Bar(target) | Floating::Card(target) => Some(target),
        }
    }

    /// Recolours the highlight of the card, or marks the selection. Returns the highlight.
    pub fn mark(&mut self, color: HighlightColor, cx: &mut Context<Self>) -> Option<u64> {
        self.last_color = color;
        let target = match self.floating.as_ref()? {
            Floating::Bar(target) | Floating::Card(target) => target.clone(),
        };
        cx.notify();
        if let Some(highlight) = target.highlight.and_then(|id| self.highlights.get_mut(id)) {
            highlight.color = color;
            return Some(highlight.id);
        }
        if target.selection.is_empty() {
            return None;
        }
        let id = self.highlights.add(Highlight {
            id: 0,
            side: target.side,
            parts: target.selection.parts,
            color,
            // One running text: where the page broke the lines means nothing in a list of highlights.
            text: target.selection.text.lines().map(str::trim).collect::<Vec<_>>().join(" "),
            paragraph: target.paragraph,
            note: String::new(),
        });
        self.target_mut()?.highlight = Some(id);
        Some(id)
    }

    pub(super) fn mark_from_bar(&mut self, color: HighlightColor, window: &mut Window, cx: &mut Context<Self>) {
        self.mark(color, cx);
        if self.has_bar() {
            for pane in self.panes.clone() {
                pane.update(cx, |pane, cx| pane.clear_selection(cx));
            }
            self.close_floating(window, cx);
        }
    }

    /// Opens the card on the current selection with the caret in the note.
    pub(super) fn write_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target_mut().cloned() else {
            return;
        };
        if self.has_bar() {
            self.open_card(target, window, cx);
        }
        self.note.update(cx, |note, cx| note.focus(window, cx));
    }

    /// Saves the note on the highlight of the card. A paragraph that has none gets one.
    pub fn save_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.note.read(cx).value().trim().to_owned();
        let highlight = match self.floating.as_ref() {
            Some(Floating::Card(target)) => target.highlight,
            _ => return,
        };
        let Some(id) = highlight.or_else(|| self.mark(self.last_color, cx)) else {
            return;
        };
        if let Some(highlight) = self.highlights.get_mut(id) {
            highlight.note = text.clone();
        }
        self.note.update(cx, |note, cx| note.set_value(text.clone(), window, cx));
        self.saved_note = text;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn unmark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.target_mut().and_then(|t| t.highlight.take()) {
            self.highlights.remove(id);
            self.saved_note.clear();
            self.note.update(cx, |note, cx| note.set_value("", window, cx));
            cx.notify();
        }
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        let selected = Side::BOTH.iter().map(|side| self.pane(*side).read(cx).selection()).find(|s| !s.is_empty()).map(|s| s.text.clone());
        let text = selected.or_else(|| match self.floating.as_ref()? {
            Floating::Bar(target) | Floating::Card(target) => Some(target.selection.text.clone()),
        });
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn swatches(&self, highlight: Option<u64>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = ReaderColors::of(cx);
        let marked = highlight.and_then(|id| self.highlights.get(id)).map(|h| h.color);
        let ring = marked.unwrap_or(self.last_color);
        div().flex().gap(px(2.0)).children(HighlightColor::ALL.map(|color| {
            let hint = if color == self.last_color { format!("{} (H)", color.meaning()) } else { color.meaning().to_owned() };
            Button::new(("mark", color as usize))
                .ghost()
                .small()
                .tooltip(hint)
                .accessibility_label(format!("Highlight {}: {}", color.name(), color.meaning()))
                .selected(marked == Some(color))
                .child(
                    div()
                        .size(px(16.0))
                        .rounded_full()
                        .bg(colors.highlight(color).opacity(1.0))
                        .border_color(cx.theme().foreground)
                        .when(color == ring, |this| this.border_2()),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.mark_from_bar(color, window, cx)))
        }))
    }

    pub(super) fn bar(&self, target: &Target, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (page, boxes) = target.selection.parts.last()?;
        let area = self.pane(target.side).read(cx).on_screen(*page, union(boxes)?)?;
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
                    .tooltip("Highlight và viết ghi chú (N)")
                    .on_click(cx.listener(|this, _, window, cx| this.write_note(window, cx))),
            )
            .child(Button::new("bar-copy").ghost().small().icon(IconName::Copy).label("Sao chép").on_click(cx.listener(
                |this, _, window, cx| {
                    this.copy(cx);
                    this.close_floating(window, cx);
                },
            )));
        Some(Self::float(at, anchor, content))
    }

    pub(super) fn card(&self, target: &Target, cx: &mut Context<Self>) -> Option<AnyElement> {
        let paragraph = target.paragraph.as_ref().and_then(|id| self.map.get(id));
        let highlight = target.highlight.and_then(|id| self.highlights.get(id));
        let boxes = match (paragraph, highlight) {
            (Some(p), _) => self.shown_boxes(p, target.side, cx),
            (None, Some(h)) => h.parts.iter().find(|(page, _)| *page == target.page)?.1.clone(),
            (None, None) => target.selection.parts.last()?.1.clone(),
        };
        let area = self.pane(target.side).read(cx).on_screen(target.page, union(&boxes)?)?;
        let (at, anchor, height) = self.beside(area, target.side, CARD_HEIGHT, cx);
        // A narrow window has no room beside the text: the card is a drawer at the bottom.
        let drawer = self.narrow;
        let height = if drawer { (self.area.size.height.as_f32() * 0.7).min(CARD_HEIGHT) } else { height };
        let (translation, original) = match (paragraph, highlight) {
            (Some(p), _) => (p.translation.clone(), p.source.clone()),
            (None, Some(h)) => (h.text.clone(), String::new()),
            (None, None) => (target.selection.text.clone(), String::new()),
        };
        let copied = translation.clone();
        let muted = cx.theme().muted_foreground;
        let label = |text: &'static str| div().text_size(px(12.0)).text_color(muted).child(text);
        let content = div()
            .id("paragraph-card")
            .test_support()
            .key_context("Card")
            .occlude()
            .map(|card| if drawer { card.w_full() } else { card.w(px(CARD_WIDTH)) })
            .max_h(px(height))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_lg()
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
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .flex_shrink(1.0)
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().font_family(SERIF).text_size(px(16.0)).line_height(px(25.0)).child(translation))
                    .when(!original.is_empty(), |this| {
                        this.child(label("Bản gốc")).child(div().font_family(SERIF).line_height(px(21.0)).text_color(muted).child(original))
                    }),
            )
            .child(
                div().flex().items_center().justify_between().child(self.swatches(target.highlight, cx)).when(
                    target.highlight.is_some(),
                    |this| {
                        this.child(
                            Button::new("card-unmark")
                                .ghost()
                                .small()
                                .icon(IconName::Delete)
                                .label("Bỏ đánh dấu")
                                .on_click(cx.listener(|this, _, window, cx| this.unmark(window, cx))),
                        )
                    },
                ),
            )
            .child(Textarea::new(&self.note).aria_label("Ghi chú của bạn").h(px(84.0)).flex_none())
            .child(
                div().flex().justify_end().child(
                    Button::new("card-save")
                        .primary()
                        .small()
                        .label("Lưu ghi chú")
                        .disabled(!self.is_writing(cx))
                        .tooltip(hint("Lưu", &["⌘", "Enter"]))
                        .on_click(cx.listener(|this, _, window, cx| this.save_note(window, cx))),
                ),
            );
        if drawer {
            return Some(deferred(div().absolute().left_0().right_0().bottom_0().child(content)).with_priority(1).into_any_element());
        }
        Some(Self::float(at, anchor, content))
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
