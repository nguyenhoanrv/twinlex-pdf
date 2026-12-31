//! The window: both panes, their shared zoom and scroll, highlights, and the card of a paragraph.

use std::path::PathBuf;
use std::time::Duration;

use gpui_fps::fps_monitor;
use gpui_kit::base::resize_handle;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::resizable::resize_handle_appearance;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, Axis, Bounds, ClipboardItem, Context, DragMoveEvent, Empty, Entity, FocusHandle, Focusable, KeyBinding,
    KeyDownEvent, PathBuilder, PinchEvent, Pixels, Point, SharedString, Subscription, Window, actions, anchored, canvas, deferred, div, point, px,
    size,
};

use crate::Side;
use crate::document::{Document, TextSelection};
use crate::geometry::{PageBox, Rotation, ScreenRect, pair_thread, union};
use crate::highlights::{Highlight, HighlightColor, Highlights};
use crate::layout::{PagePoint, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP, Zoom};
use crate::page_cache::{LIMIT_BYTES, PageCache};
use crate::pane::{Mark, Pane, PaneEvent};
use crate::paragraph_map::{Paragraph, ParagraphMap};
use crate::sync::SyncScroll;
use crate::theme::{self, ReaderColors, SERIF};

const BAR_HEIGHT: f32 = 44.0;
const CARD_WIDTH: f32 = 420.0;
const CARD_HEIGHT: f32 = 520.0;
const CARD_MIN_HEIGHT: f32 = 300.0;

/// Between a card or bar and the text it belongs to, and to the edge of the window.
const SPACE: f32 = 8.0;

/// Share of the width the original takes when both panes show.
const SPLIT_MIN: f32 = 0.25;
const SPLIT_MAX: f32 = 0.75;
const SPLIT_STEP: f32 = 0.05;

/// The pointer lights a paragraph again this long after the last scroll.
const HOVER_AFTER_SCROLL: Duration = Duration::from_millis(150);

actions!(
    reader,
    [
        ZoomIn,
        ZoomOut,
        ZoomFit,
        Copy,
        Dismiss,
        MarkSelection,
        WriteNote,
        SaveNote,
        NextPage,
        PreviousPage,
        ToggleSync,
        ShowBoth,
        ShowSource,
        ShowTranslation,
        ToggleStats,
        ToggleDark,
        Quit
    ]
);

/// Cmd on macOS, Ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! main_key {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! main_key {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

/// How a shortcut is written on this system.
fn shortcut(key: &str, shift: bool) -> String {
    match (cfg!(target_os = "macos"), shift) {
        (true, true) => format!("⇧⌘{key}"),
        (true, false) => format!("⌘{key}"),
        (false, true) => format!("Ctrl+Shift+{key}"),
        (false, false) => format!("Ctrl+{key}"),
    }
}

pub fn bind_keys(cx: &mut App) {
    const ANYWHERE: Option<&str> = Some("Reader");
    // Single keys must stay ordinary letters while a note is written, and the arrows move the divider while it has the focus.
    const READING: Option<&str> = Some("Reader && !Input && !Divider");
    cx.bind_keys([
        KeyBinding::new(main_key!("="), ZoomIn, ANYWHERE),
        KeyBinding::new(main_key!("+"), ZoomIn, ANYWHERE),
        KeyBinding::new(main_key!("-"), ZoomOut, ANYWHERE),
        KeyBinding::new(main_key!("0"), ZoomFit, ANYWHERE),
        KeyBinding::new(main_key!("c"), Copy, READING),
        KeyBinding::new("escape", Dismiss, ANYWHERE),
        KeyBinding::new("h", MarkSelection, READING),
        KeyBinding::new("n", WriteNote, READING),
        KeyBinding::new(main_key!("enter"), SaveNote, Some("Card")),
        KeyBinding::new("right", NextPage, READING),
        KeyBinding::new("space", NextPage, READING),
        KeyBinding::new("left", PreviousPage, READING),
        KeyBinding::new("shift-space", PreviousPage, READING),
        KeyBinding::new(main_key!("shift-l"), ToggleSync, ANYWHERE),
        KeyBinding::new(main_key!("shift-0"), ShowBoth, READING),
        KeyBinding::new(main_key!("shift-1"), ShowSource, READING),
        KeyBinding::new(main_key!("shift-2"), ShowTranslation, READING),
        KeyBinding::new(main_key!("shift-f"), ToggleStats, ANYWHERE),
        KeyBinding::new(main_key!("shift-d"), ToggleDark, ANYWHERE),
        KeyBinding::new(main_key!("q"), Quit, None),
    ]);
}

#[derive(Clone, Debug)]
pub struct Files {
    pub source: PathBuf,
    pub translation: PathBuf,
    pub paragraphs: Option<PathBuf>,
}

/// What the floating card or bar works on.
#[derive(Clone, Debug)]
struct Target {
    side: Side,
    page: usize,
    paragraph: Option<String>,
    highlight: Option<u64>,
    /// What a new highlight covers.
    selection: TextSelection,
}

#[derive(Clone, Debug)]
enum Floating {
    /// Over text the user selected.
    Bar(Target),
    /// The card of a paragraph or a highlight.
    Card(Target),
}

#[derive(Clone)]
struct SplitDrag;

impl Render for SplitDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub struct Reader {
    panes: [Entity<Pane>; 2],
    cache: PageCache,
    map: ParagraphMap,
    /// Why there is no paragraph map although one was given.
    map_error: Option<SharedString>,
    highlights: Highlights,
    sync: SyncScroll,
    zoom: Zoom,
    split: f32,
    solo: Option<Side>,
    last_scroll: [f32; 2],
    scrolled_at: Option<std::time::Instant>,
    hovered: Option<String>,
    floating: Option<Floating>,
    note: Entity<TextareaState>,
    saved_note: String,
    last_color: HighlightColor,
    show_stats: bool,
    focus: FocusHandle,
    split_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for Reader {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Reader {
    /// An empty reader. `open` fills it.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cache = PageCache::new(LIMIT_BYTES);
        let panes = Side::BOTH.map(|side| cx.new(|_| Pane::new(side, cache.clone())));
        let note = cx.new(|cx| TextareaState::new(window, cx).placeholder("Ghi chú của bạn"));
        let mut subscriptions = Vec::new();
        for (side, pane) in Side::BOTH.into_iter().zip(&panes) {
            subscriptions.push(cx.subscribe_in(pane, window, move |this, _, event, window, cx| this.pane_event(side, event, window, cx)));
        }
        subscriptions.push(cx.subscribe(&note, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            panes,
            cache,
            map: ParagraphMap::default(),
            map_error: None,
            highlights: Highlights::default(),
            sync: SyncScroll::default(),
            zoom: Zoom::FitWidth,
            split: 0.5,
            solo: None,
            last_scroll: [0.0; 2],
            scrolled_at: None,
            hovered: None,
            floating: None,
            note,
            saved_note: String::new(),
            last_color: HighlightColor::Yellow,
            show_stats: true,
            focus,
            split_focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Opens the files in the background; the panes say what is going on.
    pub fn open(&mut self, files: Files, cx: &mut Context<Self>) {
        for (side, path) in Side::BOTH.into_iter().zip([files.source, files.translation]) {
            self.panes[side.index()].update(cx, |pane, cx| pane.set_loading(cx));
            let opening = cx.background_spawn(async move { Document::open(&path) });
            cx.spawn(async move |this, cx| {
                let document = opening.await;
                let _ = this.update(cx, |this, cx| this.set_document(side, document, cx));
            })
            .detach();
        }
        if let Some(path) = files.paragraphs {
            let loading = cx.background_spawn(async move { ParagraphMap::load(&path) });
            cx.spawn(async move |this, cx| {
                let map = loading.await;
                let _ = this.update(cx, |this, cx| {
                    match map {
                        Ok(map) => this.set_map(map, cx),
                        Err(error) => this.map_error = Some(format!("Không đọc được paragraphs.json: {error:#}").into()),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub fn set_document(&mut self, side: Side, document: anyhow::Result<Document>, cx: &mut Context<Self>) {
        self.panes[side.index()].update(cx, |pane, cx| pane.set_document(document, cx));
        self.sync.lead(Side::Source);
        cx.notify();
    }

    pub fn set_map(&mut self, map: ParagraphMap, cx: &mut Context<Self>) {
        self.map = map;
        self.map_error = None;
        cx.notify();
    }

    pub fn pane(&self, side: Side) -> &Entity<Pane> {
        &self.panes[side.index()]
    }

    pub fn cache(&self) -> &PageCache {
        &self.cache
    }

    pub fn highlights(&self) -> &Highlights {
        &self.highlights
    }

    pub fn split(&self) -> f32 {
        self.split
    }

    pub fn solo(&self) -> Option<Side> {
        self.solo
    }

    pub fn sync_enabled(&self) -> bool {
        self.sync.enabled()
    }

    pub fn set_stats(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_stats = show;
        cx.notify();
    }

    /// The paragraph lit in both panes: the one of the card, else the one under the pointer.
    pub fn linked(&self) -> Option<&str> {
        self.active().or(self.hovered.as_deref())
    }

    fn active(&self) -> Option<&str> {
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

    /// Both panes drawn at the current scale.
    pub fn is_drawn(&self, cx: &App) -> bool {
        self.visible_sides().all(|side| self.pane(side).read(cx).is_drawn())
    }

    fn visible_sides(&self) -> impl Iterator<Item = Side> + use<> {
        let solo = self.solo;
        Side::BOTH.into_iter().filter(move |side| solo.is_none_or(|s| s == *side))
    }

    fn info_rotation(&self, side: Side, page: usize, cx: &App) -> Rotation {
        self.pane(side).read(cx).page_info(page).map(|p| p.rotation).unwrap_or_default()
    }

    /// Boxes of a paragraph on the displayed page.
    fn shown_boxes(&self, paragraph: &Paragraph, side: Side, cx: &App) -> Vec<PageBox> {
        let rotation = self.info_rotation(side, paragraph.page, cx);
        paragraph.boxes(side).iter().map(|b| rotation.show(*b)).collect()
    }

    fn pane_event(&mut self, side: Side, event: &PaneEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PaneEvent::Pressed => {
                window.focus(&self.focus, cx);
                if !self.is_writing(cx) {
                    self.close_floating(window, cx);
                }
                self.pane(side.other()).clone().update(cx, |pane, cx| pane.clear_selection(cx));
            }
            PaneEvent::Clicked { at } => self.clicked(side, *at, window, cx),
            PaneEvent::Selected => self.selected(side, window, cx),
            PaneEvent::Hovered(at) => self.hover(side, *at, cx),
        }
    }

    fn hover(&mut self, side: Side, at: Option<PagePoint>, cx: &mut Context<Self>) {
        let resting = self.scrolled_at.is_none_or(|t| t.elapsed() >= HOVER_AFTER_SCROLL);
        let hovered = at.filter(|_| resting).and_then(|at| self.paragraph_at(side, at, cx)).map(|p| p.id.clone());
        if hovered != self.hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }

    fn fractions(&self, side: Side, at: PagePoint, cx: &App) -> Option<(f32, f32)> {
        let size = self.pane(side).read(cx).page_info(at.page)?.size;
        Some((at.x / size.width, at.y / size.height))
    }

    fn paragraph_at(&self, side: Side, at: PagePoint, cx: &App) -> Option<&Paragraph> {
        let (x, y) = self.fractions(side, at, cx)?;
        self.map.hit(side, at.page, x, y, self.info_rotation(side, at.page, cx))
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

    fn open_card(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        self.saved_note = target.highlight.and_then(|id| self.highlights.get(id)).map(|h| h.note.clone()).unwrap_or_default();
        self.note.update(cx, |note, cx| note.set_value(self.saved_note.clone(), window, cx));
        self.floating = Some(Floating::Card(target));
        cx.notify();
    }

    fn selected(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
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

    /// Scrolls one pane to a paragraph that is not all in view, and leaves the other pane alone.
    fn bring_into_view(&mut self, paragraph: &Paragraph, side: Side, cx: &mut Context<Self>) {
        let Some(area) = union(&self.shown_boxes(paragraph, side, cx)) else {
            return;
        };
        let pane = self.pane(side).clone();
        if let Some(top) = pane.read(cx).reveal(paragraph.page, area) {
            pane.update(cx, |pane, cx| pane.scroll_to(top, cx));
            self.placed(side, top);
        }
    }

    /// A pane was scrolled by the program: the other pane does not follow and nothing closes because of it.
    fn placed(&mut self, side: Side, top: f32) {
        self.sync.placed(side, top);
        self.last_scroll[side.index()] = top;
    }

    /// A note with text that is not saved yet, or the caret in it, keeps the card open.
    fn is_writing(&self, cx: &App) -> bool {
        matches!(self.floating, Some(Floating::Card(_))) && self.note.read(cx).value().as_ref() != self.saved_note
    }

    fn close_floating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn mark_from_bar(&mut self, color: HighlightColor, window: &mut Window, cx: &mut Context<Self>) {
        self.mark(color, cx);
        if self.has_bar() {
            for pane in self.panes.clone() {
                pane.update(cx, |pane, cx| pane.clear_selection(cx));
            }
            self.close_floating(window, cx);
        }
    }

    /// Opens the card on the current selection with the caret in the note.
    fn write_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn copy(&mut self, cx: &mut Context<Self>) {
        let selected = Side::BOTH.iter().map(|side| self.pane(*side).read(cx).selection()).find(|s| !s.is_empty()).map(|s| s.text.clone());
        let text = selected.or_else(|| match self.floating.as_ref()? {
            Floating::Bar(target) | Floating::Card(target) => Some(target.selection.text.clone()),
        });
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Esc closes one thing at a time: the bar or card, then the single-pane view.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating.is_some() {
            for pane in self.panes.clone() {
                pane.update(cx, |pane, cx| pane.clear_selection(cx));
            }
            self.close_floating(window, cx);
        } else {
            self.solo = None;
            cx.notify();
        }
    }

    /// Same zoom for both panes. `anchor` is a point of `leader`'s pane that stays in place; without one the middle does.
    fn set_zoom(&mut self, zoom: Zoom, leader: Side, anchor: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.zoom = zoom;
        for side in Side::BOTH {
            let pane = self.pane(side).clone();
            pane.update(cx, |pane, cx| {
                let (w, h) = pane.layout().viewport();
                let point = anchor.filter(|_| side == leader).unwrap_or((w / 2.0, anchor.map_or(h / 2.0, |(_, y)| y)));
                pane.set_zoom(zoom, point, cx);
            });
            // The layout moved, not the reader.
            self.last_scroll[side.index()] = pane.read(cx).scroll_top();
        }
        self.sync.lead(leader);
        cx.notify();
    }

    fn leading_side(&self) -> Side {
        self.solo.unwrap_or(Side::Source)
    }

    pub fn zoom_by(&mut self, factor: f32, leader: Side, anchor: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let zoom = (self.pane(leader).read(cx).layout().zoom() * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.set_zoom(Zoom::Factor(zoom), leader, anchor, cx);
    }

    pub fn zoom_fit(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(Zoom::FitWidth, self.leading_side(), None, cx);
    }

    fn pinch(&mut self, side: Side, event: &PinchEvent, cx: &mut Context<Self>) {
        let at = event.position - self.pane(side).read(cx).bounds().origin;
        self.zoom_by(1.0 + event.delta, side, Some((at.x.as_f32(), at.y.as_f32())), cx);
    }

    /// Both panes, even while they do not scroll together.
    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        for side in Side::BOTH {
            let pane = self.pane(side).clone();
            let top = pane.read(cx).page_top(page);
            pane.update(cx, |pane, cx| pane.scroll_to(top, cx));
            self.placed(side, top);
        }
        cx.notify();
    }

    fn turn_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        let pane = self.pane(self.leading_side()).read(cx);
        let page = pane.layout().position(pane.scroll_top() + 1.0).page;
        self.go_to_page(if forward { page + 1 } else { page.saturating_sub(1) }, cx);
    }

    pub fn set_sync(&mut self, on: bool, cx: &mut Context<Self>) {
        self.sync.set_enabled(on);
        cx.notify();
    }

    /// Shows one side alone; the same side again goes back to both.
    pub fn toggle_solo(&mut self, side: Side, cx: &mut Context<Self>) {
        self.solo = if self.solo == Some(side) { None } else { Some(side) };
        cx.notify();
    }

    pub fn set_split(&mut self, share: f32, cx: &mut Context<Self>) {
        self.split = share.clamp(SPLIT_MIN, SPLIT_MAX);
        cx.notify();
    }

    fn split_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let share = match event.keystroke.key.as_str() {
            "left" => self.split - SPLIT_STEP,
            "right" => self.split + SPLIT_STEP,
            "home" => SPLIT_MIN,
            "end" => SPLIT_MAX,
            "enter" => 0.5,
            _ => return,
        };
        self.set_split(share, cx);
        cx.stop_propagation();
    }

    /// Runs before the panes draw: their places in the window, the shared scroll, and what is lit.
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for image in self.cache.take_dropped() {
            cx.drop_image(image, Some(window));
        }
        let whole = window.viewport_size();
        let height = (whole.height - px(BAR_HEIGHT)).max(px(0.0));
        let middle = (whole.width * self.split).round();
        for side in Side::BOTH {
            let (left, right) = match (self.solo, side) {
                (Some(_), _) => (px(0.0), whole.width),
                (None, Side::Source) => (px(0.0), middle),
                (None, Side::Translation) => (middle, whole.width),
            };
            let bounds = Bounds { origin: point(left, px(BAR_HEIGHT)), size: size(right - left, height) };
            let pane = self.pane(side).clone();
            let before = pane.read(cx).layout().zoom();
            pane.update(cx, |pane, cx| pane.set_frame(bounds, window.scale_factor(), cx));
            if pane.read(cx).layout().zoom() != before {
                self.last_scroll[side.index()] = pane.read(cx).scroll_top();
                self.sync.lead(self.leading_side());
            }
        }

        let scroll = self.panes.each_ref().map(|pane| pane.read(cx).scroll_top());
        if scroll != self.last_scroll {
            self.scrolled_at = Some(std::time::Instant::now());
            self.hovered = None;
            if self.floating.is_some() && !self.is_writing(cx) {
                self.close_floating(window, cx);
            }
        }
        let layouts = self.panes.each_ref().map(|pane| pane.read(cx).layout().clone());
        if let Some((side, top)) = self.sync.follow(scroll, layouts.each_ref()) {
            self.pane(side).clone().update(cx, |pane, cx| pane.scroll_to(top, cx));
        }
        self.last_scroll = self.panes.each_ref().map(|pane| pane.read(cx).scroll_top());
        self.light(cx);
    }

    /// Gives each pane its coloured areas.
    fn light(&mut self, cx: &mut Context<Self>) {
        let colors = ReaderColors::of(cx);
        let mut marks: [Vec<Mark>; 2] = Default::default();
        for highlight in self.highlights.all() {
            let color = colors.highlight(highlight.color);
            for (page, boxes) in &highlight.parts {
                marks[highlight.side.index()].push(Mark { page: *page, boxes: boxes.clone(), color });
            }
            // The other side shows the whole paragraph faintly.
            if let Some(paragraph) = highlight.paragraph.as_ref().and_then(|id| self.map.get(id)) {
                let other = highlight.side.other();
                let boxes = self.shown_boxes(paragraph, other, cx);
                marks[other.index()].push(Mark { page: paragraph.page, boxes, color: color.opacity(0.45) });
            }
        }
        let mut spotlight = [None; 2];
        if self.solo.is_none() {
            let active = self.active().is_some();
            if let Some(paragraph) = self.linked().and_then(|id| self.map.get(id)) {
                for side in Side::BOTH {
                    // Selected text shows its own colour on the side it is on.
                    if matches!(&self.floating, Some(Floating::Bar(target)) if target.side == side) {
                        continue;
                    }
                    let boxes = self.shown_boxes(paragraph, side, cx);
                    if self.card_paragraph().is_some() {
                        spotlight[side.index()] = union(&boxes).map(|b| (paragraph.page, b));
                    }
                    let color = if active { colors.link_pair } else { colors.link_pair.opacity(0.6) };
                    marks[side.index()].push(Mark { page: paragraph.page, boxes, color });
                }
            }
        }
        for ((pane, marks), spotlight) in self.panes.clone().into_iter().zip(marks).zip(spotlight) {
            pane.update(cx, |pane, cx| pane.set_marks(marks, spotlight, cx));
        }
    }

    /// Where a paragraph is on screen, on one side.
    fn on_screen(&self, id: &str, side: Side, cx: &App) -> Option<ScreenRect> {
        let paragraph = self.map.get(id)?;
        self.pane(side).read(cx).on_screen(paragraph.page, union(&self.shown_boxes(paragraph, side, cx))?)
    }

    fn thread(&self, cx: &App) -> Option<AnyElement> {
        if self.solo.is_some() {
            return None;
        }
        let id = self.linked()?;
        let boxes = Side::BOTH.map(|side| self.on_screen(id, side, cx));
        let views = Side::BOTH.map(|side| {
            let b = self.pane(side).read(cx).bounds();
            ScreenRect { left: b.left().as_f32(), top: b.top().as_f32(), right: b.right().as_f32(), bottom: b.bottom().as_f32() }
        });
        let [a, b] = pair_thread(boxes, views)?.map(|[x, y]| point(px(x), px(y)));
        let color = cx.theme().primary;
        let line = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let middle = (a.x + b.x) / 2.0;
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(a);
                path.cubic_bezier_to(b, point(middle, a.y), point(middle, b.y));
                // A path this short always builds; without one there is only no line to see.
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            },
        );
        Some(line.absolute().inset_0().into_any_element())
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

    fn bar(&self, target: &Target, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (page, boxes) = target.selection.parts.last()?;
        let area = self.pane(target.side).read(cx).on_screen(*page, union(boxes)?)?;
        let (at, anchor, _) = self.beside(area, target.side, BAR_HEIGHT, cx);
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

    fn card(&self, target: &Target, cx: &mut Context<Self>) -> Option<AnyElement> {
        let paragraph = target.paragraph.as_ref().and_then(|id| self.map.get(id));
        let highlight = target.highlight.and_then(|id| self.highlights.get(id));
        let boxes = match (paragraph, highlight) {
            (Some(p), _) => self.shown_boxes(p, target.side, cx),
            (None, Some(h)) => h.parts.iter().find(|(page, _)| *page == target.page)?.1.clone(),
            (None, None) => target.selection.parts.last()?.1.clone(),
        };
        let area = self.pane(target.side).read(cx).on_screen(target.page, union(&boxes)?)?;
        let (at, anchor, height) = self.beside(area, target.side, CARD_HEIGHT, cx);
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
            .key_context("Card")
            .occlude()
            .w(px(CARD_WIDTH))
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
                        .tooltip(shortcut("Enter", false))
                        .on_click(cx.listener(|this, _, window, cx| this.save_note(window, cx))),
                ),
            );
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

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pane = self.pane(self.leading_side()).read(cx);
        let pages = pane.layout().page_count();
        let place = if pages == 0 { String::new() } else { format!("Trang {} / {pages}", pane.reading_page() + 1) };
        let zoom = format!("{:.0}%", pane.layout().zoom() * 100.0);
        let muted = cx.theme().muted_foreground;
        let solo = |side: Side, key: &str, cx: &mut Context<Self>| {
            Button::new(("solo", side.index()))
                .ghost()
                .small()
                .label(side.label())
                .selected(self.solo == Some(side))
                .tooltip(format!("Xem riêng {} ({})", side.label().to_lowercase(), shortcut(key, true)))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_solo(side, cx)))
        };
        TitleBar::new().h(px(BAR_HEIGHT)).child(
            div()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(12.0))
                .pr(px(12.0))
                .child(div().flex().child(solo(Side::Source, "1", cx)).child(solo(Side::Translation, "2", cx)))
                .child(div().w(px(120.0)).text_color(muted).child(place))
                .children(self.map_error.clone().map(|e| div().text_color(cx.theme().danger).truncate().child(e)))
                .child(div().flex_1())
                .child(
                    Switch::new("sync")
                        .label("Cuộn đồng bộ")
                        .checked(self.sync.enabled())
                        .tooltip(shortcut("L", true))
                        .on_change(cx.listener(|this, on: &bool, _, cx| this.set_sync(*on, cx))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            Button::new("zoom-out")
                                .ghost()
                                .small()
                                .icon(IconName::Minus)
                                .tooltip(format!("Thu nhỏ ({})", shortcut("−", false)))
                                .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.0 / ZOOM_STEP, this.leading_side(), None, cx))),
                        )
                        .child(
                            Button::new("zoom-fit")
                                .ghost()
                                .small()
                                .w(px(64.0))
                                .label(zoom)
                                .tooltip(format!("Vừa chiều ngang ({})", shortcut("0", false)))
                                .on_click(cx.listener(|this, _, _, cx| this.zoom_fit(cx))),
                        )
                        .child(
                            Button::new("zoom-in")
                                .ghost()
                                .small()
                                .icon(IconName::Plus)
                                .tooltip(format!("Phóng to ({})", shortcut("+", false)))
                                .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, this.leading_side(), None, cx))),
                        ),
                )
                .child(
                    Button::new("dark")
                        .ghost()
                        .small()
                        .icon(if cx.theme().is_dark() { IconName::Sun } else { IconName::Moon })
                        .tooltip(format!("Sáng, tối ({})", shortcut("D", true)))
                        .on_click(|_, _, cx| theme::toggle_mode(cx)),
                )
                .child(
                    Button::new("stats")
                        .ghost()
                        .small()
                        .icon(IconName::Cpu)
                        .selected(self.show_stats)
                        .tooltip(format!("Khung hình và RAM ({})", shortcut("F", true)))
                        .on_click(cx.listener(|this, _, _, cx| this.set_stats(!this.show_stats, cx))),
                ),
        )
    }

    fn divider(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let share = self.split;
        div()
            .id("split")
            .absolute()
            .top(px(BAR_HEIGHT))
            .bottom_0()
            .left(gpui_kit::relative(share))
            .w(px(0.0))
            .key_context("Divider")
            .track_focus(&self.split_focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.split_key(event, cx)))
            .child(
                resize_handle::<SplitDrag, SplitDrag>("split-handle", Axis::Horizontal)
                    .with_appearance(resize_handle_appearance())
                    .on_drag(SplitDrag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                    .on_click(cx.listener(|this, event: &gpui_kit::ClickEvent, window, cx| {
                        window.focus(&this.split_focus, cx);
                        if event.click_count() == 2 {
                            this.set_split(0.5, cx);
                        }
                    })),
            )
    }
}

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare(window, cx);
        let floating = match self.floating.clone() {
            Some(Floating::Bar(target)) => self.bar(&target, cx),
            Some(Floating::Card(target)) => self.card(&target, cx),
            None => None,
        };
        let panes = self.visible_sides().map(|side| {
            let pane = self.pane(side).clone();
            div()
                .id(("side", side.index()))
                .w(pane.read(cx).bounds().size.width)
                .h_full()
                .flex_none()
                .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| this.pinch(side, event, cx)))
                .child(pane)
        });
        let panes: Vec<_> = panes.collect();
        div()
            .id("reader")
            .key_context("Reader")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(cx.theme().font_family.clone())
            .text_size(cx.theme().font_size)
            .child(self.toolbar(cx))
            .child(div().flex_1().min_h_0().flex().children(panes))
            .children(self.thread(cx))
            .when(self.solo.is_none(), |this| this.child(self.divider(cx)))
            .children(floating)
            .when(self.show_stats, |this| this.child(fps_monitor(window, cx).anchor(Anchor::BottomRight)))
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<SplitDrag>, _, cx| {
                let bounds: Bounds<Pixels> = event.bounds;
                this.set_split((event.event.position.x - bounds.left()) / bounds.size.width, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(ZOOM_STEP, this.leading_side(), None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(1.0 / ZOOM_STEP, this.leading_side(), None, cx)))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| this.zoom_fit(cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &MarkSelection, window, cx| this.mark_from_bar(this.last_color, window, cx)))
            .on_action(cx.listener(|this, _: &WriteNote, window, cx| this.write_note(window, cx)))
            .on_action(cx.listener(|this, _: &SaveNote, window, cx| this.save_note(window, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.turn_page(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.turn_page(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleSync, _, cx| this.set_sync(!this.sync.enabled(), cx)))
            .on_action(cx.listener(|this, _: &ShowBoth, _, cx| {
                this.solo = None;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowSource, _, cx| this.toggle_solo(Side::Source, cx)))
            .on_action(cx.listener(|this, _: &ShowTranslation, _, cx| this.toggle_solo(Side::Translation, cx)))
            .on_action(cx.listener(|this, _: &ToggleStats, _, cx| this.set_stats(!this.show_stats, cx)))
            .on_action(|_: &ToggleDark, _, cx| theme::toggle_mode(cx))
    }
}
