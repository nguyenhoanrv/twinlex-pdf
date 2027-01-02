//! The reader: the original beside its translation, with one zoom and one scroll, and everything around the pages.

pub mod document;
pub mod editing;
mod chat_tab;
mod explain;
mod find;
mod first_hint;
mod floating;
pub mod geometry;
mod glossary_tab;
pub mod layout;
mod marking;
pub(crate) mod notes_tab;
pub mod opening;
pub mod outline;
pub mod page_bar;
pub mod page_cache;
pub mod pane;
pub mod paragraph_map;
pub mod preview;
pub mod report;
mod report_tab;
mod review_dialog;
pub mod sidebar;
pub mod sync;
mod title_bar;
mod translation;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::input::Copy;
use gpui_kit::base::resize_handle;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::resizable::resize_handle_appearance;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, Bounds, Context, DragMoveEvent, Empty, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseMoveEvent,
    PathBuilder, PinchEvent, Pixels, ScrollEvent, SharedString, Subscription, Task, Window, canvas, div, point, px, size,
};

use crate::actions::*;
use crate::notes::HighlightColor;
use crate::shell::Goal;
use desktop_core::contracts::notes;
use crate::queue::Queue;
use crate::theme::ReaderColors;
use chat_tab::ChatTab;
use editing::Editing;
use explain::Explanation;
use find::Find;
use floating::Floating;
use glossary_tab::GlossaryTab;
use geometry::{PageBox, Rotation, ScreenRect, pair_thread, union};
use marking::Marking;
use notes_tab::NotesTab;
use layout::{PagePoint, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP, Zoom};
use opening::OpenDocument;
use page_bar::PageBar;
use page_cache::{LIMIT_BYTES, PageCache};
use pane::{Mark, Pane, PaneEvent};
use paragraph_map::{Paragraph, ParagraphMap};
use report_tab::ReportTab;
use sidebar::Panel;
use sync::SyncScroll;

/// Height of the title bar, and of the line with the name of a pane.
const BAR: f32 = 52.0;
const HEAD: f32 = 32.0;
/// Between the pages and the edge of the window.
const MARGIN: f32 = 8.0;

/// A window up to this wide shows one side at a time.
const NARROW: f32 = 760.0;

/// Share of the width the original takes when both panes show.
const SPLIT_MIN: f32 = 0.25;
const SPLIT_MAX: f32 = 0.75;
const SPLIT_STEP: f32 = 0.05;

/// The pointer lights a paragraph again this long after the last scroll.
const HOVER_AFTER_SCROLL: Duration = Duration::from_millis(150);

/// A swipe this long (px) across a narrow window shows the other side; the next one counts after a pause.
const SWIPE: f32 = 90.0;
const SWIPE_PAUSE: Duration = Duration::from_millis(600);

/// The two panes, in the order they stand on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Source,
    Translation,
}

impl From<notes::Side> for Side {
    fn from(side: notes::Side) -> Self {
        match side {
            notes::Side::Src => Side::Source,
            notes::Side::Dst => Side::Translation,
        }
    }
}

impl From<Side> for notes::Side {
    fn from(side: Side) -> Self {
        match side {
            Side::Source => notes::Side::Src,
            Side::Translation => notes::Side::Dst,
        }
    }
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Source, Side::Translation];

    pub fn other(self) -> Self {
        match self {
            Side::Source => Side::Translation,
            Side::Translation => Side::Source,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Side::Source => "Bản gốc",
            Side::Translation => "Bản dịch",
        }
    }
}

/// What the reader asks of the window around it.
#[derive(Clone, Debug, PartialEq)]
pub enum ReaderEvent {
    /// Back to the library.
    Close,
    /// Choose what to translate; starting from the chapter of a page when there is one.
    Translate(crate::translate::Want),
}

#[derive(Clone)]
struct SplitDrag;

impl Render for SplitDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[derive(Default)]
struct Swipe {
    distance: f32,
    last: Option<Instant>,
    turned: Option<Instant>,
}

pub struct Reader {
    document: OpenDocument,
    panes: [Entity<Pane>; 2],
    cache: PageCache,
    map: Arc<ParagraphMap>,
    marking: Marking,
    editing: Editing,
    notes_tab: NotesTab,
    glossary_tab: GlossaryTab,
    report_tab: ReportTab,
    chat_tab: ChatTab,
    sync: SyncScroll,
    zoom: Zoom,
    split: f32,
    solo: Option<Side>,
    /// Where to go once everything is there.
    goal: Option<Goal>,
    /// The side a narrow window shows.
    narrow_side: Side,
    narrow: bool,
    swipe: Swipe,
    /// Only the pages, nothing around them.
    focus_mode: bool,
    /// The button that leaves the focus mode shows until this runs out.
    exit_shown: Option<Task<()>>,
    /// Where the pages are, without the lines with the names of the panes.
    area: Bounds<Pixels>,
    last_scroll: [f32; 2],
    scrolled_at: Option<Instant>,
    hovered: Option<String>,
    floating: Option<Floating>,
    explanation: Option<Explanation>,
    note: Entity<TextareaState>,
    saved_note: String,
    /// The card shows the box to write the note in.
    writing: bool,
    note_error: Option<SharedString>,
    last_color: HighlightColor,
    page_bar: PageBar,
    find: Find,
    panel: Panel,
    focus: FocusHandle,
    split_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ReaderEvent> for Reader {}

impl Focusable for Reader {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Reader {
    /// The reader of one document. `open` fills it.
    pub fn new(pdf: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        // How far the translation of this document is.
        subscriptions.push(cx.observe(&Queue::global(cx), |_, _, cx| cx.notify()));
        let page_bar = PageBar::new(&mut subscriptions, window, cx);
        let find = Find::new(&mut subscriptions, window, cx);
        let glossary_tab = GlossaryTab::new(&mut subscriptions, window, cx);
        let chat_tab = ChatTab::new(&mut subscriptions, window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            document: OpenDocument::new(pdf.into()),
            panes,
            cache,
            map: Arc::default(),
            marking: Marking::default(),
            editing: Editing::default(),
            notes_tab: NotesTab::new(),
            glossary_tab,
            report_tab: ReportTab::default(),
            chat_tab,
            sync: SyncScroll::default(),
            zoom: Zoom::FitWidth,
            split: 0.5,
            solo: None,
            goal: None,
            narrow_side: Side::Source,
            narrow: false,
            swipe: Swipe::default(),
            focus_mode: false,
            exit_shown: None,
            area: Bounds::default(),
            last_scroll: [0.0; 2],
            scrolled_at: None,
            hovered: None,
            floating: None,
            explanation: None,
            note,
            saved_note: String::new(),
            writing: false,
            note_error: None,
            last_color: HighlightColor::Yellow,
            page_bar,
            find,
            panel: Panel::new(cx),
            focus,
            split_focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Gives the pictures back to the graphics card, before this reader goes away.
    pub fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cache.clear();
        self.panel.forget_pictures();
        for image in self.cache.take_dropped().into_iter().chain(self.panel.take_dropped()) {
            cx.drop_image(image, Some(window));
        }
    }

    pub fn pane(&self, side: Side) -> &Entity<Pane> {
        &self.panes[side.index()]
    }

    pub fn map(&self) -> &Arc<ParagraphMap> {
        &self.map
    }

    pub fn cache(&self) -> &PageCache {
        &self.cache
    }

    pub fn split(&self) -> f32 {
        self.split
    }

    /// The side that shows alone: the one of a narrow window, else the one the reader chose.
    pub fn solo(&self) -> Option<Side> {
        if self.narrow { Some(self.narrow_side) } else { self.solo }
    }

    pub fn sync_enabled(&self) -> bool {
        self.sync.enabled()
    }

    pub fn in_focus_mode(&self) -> bool {
        self.focus_mode
    }

    /// Every page in view drawn at the current scale.
    pub fn is_drawn(&self, cx: &App) -> bool {
        let shown = |side: &Side| *side == Side::Source || self.document.is_translated();
        self.visible_sides().filter(shown).all(|side| self.pane(side).read(cx).is_drawn())
    }

    fn visible_sides(&self) -> impl Iterator<Item = Side> + use<> {
        let solo = self.solo();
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
                if !self.is_held(cx) {
                    self.close_floating(window, cx);
                }
                self.pane(side.other()).clone().update(cx, |pane, cx| pane.clear_selection(cx));
            }
            PaneEvent::Clicked { at } => self.clicked(side, *at, window, cx),
            PaneEvent::Selected => self.selected(side, window, cx),
            PaneEvent::Hovered(at) => self.hover(side, *at, cx),
            PaneEvent::Refused { id } => self.open_paragraph(id, window, cx),
            PaneEvent::Translate { page } => cx.emit(ReaderEvent::Translate(crate::translate::Want::ChapterOf(*page))),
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

    /// Scrolls one pane to a paragraph that is not all in view, and leaves the other pane alone.
    fn bring_into_view(&mut self, paragraph: &Paragraph, side: Side, cx: &mut Context<Self>) {
        if let Some(area) = union(&self.shown_boxes(paragraph, side, cx)) {
            self.bring_box_into_view(side, paragraph.page, area, cx);
        }
    }

    fn bring_box_into_view(&mut self, side: Side, page: usize, area: PageBox, cx: &mut Context<Self>) {
        let pane = self.pane(side).clone();
        if let Some(top) = pane.read(cx).reveal(page, area) {
            pane.update(cx, |pane, cx| pane.scroll_to(top, cx));
            self.placed(side, top);
        }
    }

    /// A pane was scrolled by the program: the other pane does not follow and nothing closes because of it.
    fn placed(&mut self, side: Side, top: f32) {
        self.sync.placed(side, top);
        self.last_scroll[side.index()] = top;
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
        self.solo().unwrap_or(Side::Source)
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

    /// The page being read.
    pub fn reading_page(&self, cx: &App) -> usize {
        self.pane(self.leading_side()).read(cx).reading_page()
    }

    /// Shows one side alone; the same side again goes back to both. A narrow window goes to that side.
    pub fn toggle_solo(&mut self, side: Side, cx: &mut Context<Self>) {
        if self.narrow {
            self.show_side(Some(side), cx);
        } else {
            self.show_side(if self.solo == Some(side) { None } else { Some(side) }, cx);
        }
    }

    pub fn show_side(&mut self, side: Option<Side>, cx: &mut Context<Self>) {
        let before = self.solo();
        if self.narrow {
            self.narrow_side = side.unwrap_or(self.narrow_side);
        } else {
            self.solo = side;
        }
        // The side that was hidden comes to the place read in the other one, also when they do not scroll together.
        if let Some(before) = before.filter(|before| Some(*before) != self.solo()) {
            let (from, to) = (self.pane(before).read(cx), self.pane(before.other()).read(cx));
            if from.document().is_some() && to.document().is_some() {
                let top = to.layout().scroll_to(from.layout().position(from.scroll_top()));
                self.pane(before.other()).clone().update(cx, |pane, cx| pane.scroll_to(top, cx));
                self.placed(before.other(), top);
            }
        }
        cx.notify();
    }

    /// Two fingers across a narrow window show the other side, unless the page is wider than the window.
    fn swiped(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(window.line_height());
        let (dx, dy) = (delta.x.as_f32(), delta.y.as_f32());
        let layout = self.pane(self.narrow_side).read(cx).layout();
        if !self.narrow || !self.document.is_translated() || dx.abs() < dy.abs() * 1.5 || layout.content_width() > layout.viewport().0 + 1.0 {
            return;
        }
        let now = cx.background_executor().now();
        let within = |at: Option<Instant>, time| at.is_some_and(|at| now.duration_since(at) < time);
        if within(self.swipe.turned, SWIPE_PAUSE) {
            return;
        }
        if !within(self.swipe.last, Duration::from_millis(180)) {
            self.swipe.distance = 0.0;
        }
        self.swipe.last = Some(now);
        self.swipe.distance += dx;
        if self.swipe.distance.abs() > SWIPE {
            self.swipe = Swipe { turned: Some(now), ..Swipe::default() };
            self.show_side(Some(if dx < 0.0 { Side::Translation } else { Side::Source }), cx);
        }
    }

    pub fn set_focus_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        self.focus_mode = on;
        self.exit_shown = None;
        if on {
            self.show_exit(cx);
        }
        cx.notify();
    }

    /// Esc closes one thing at a time: the bar or card, the panel over the pages, the focus mode, then the single-pane view.
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating.is_some() {
            self.drop_selection(cx);
            self.close_floating(window, cx);
        } else if self.glossary_tab.cancel() || !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        } else if self.panel.is_over_pages() {
            self.panel.close(cx);
        } else if self.focus_mode {
            self.set_focus_mode(false, cx);
        } else if !self.narrow {
            self.show_side(None, cx);
        }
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

    /// Where the pages go in a window this large.
    fn place(&mut self, window: &Window, cx: &mut Context<Self>) {
        let whole = window.viewport_size();
        self.narrow = whole.width.as_f32() <= NARROW;
        let (left, top, right, bottom) = if self.focus_mode {
            (0.0, 0.0, 0.0, 0.0)
        } else {
            let margin = if self.narrow { 0.0 } else { MARGIN };
            (self.panel.place(whole.width.as_f32(), cx), BAR, margin, margin)
        };
        let origin = point(px(left), px(top + HEAD));
        let size = size((whole.width - px(left + right)).max(px(0.0)), (whole.height - px(top + HEAD + bottom)).max(px(0.0)));
        self.area = Bounds { origin, size };
    }

    /// Runs before the panes draw: their places in the window, the shared scroll, and what is lit.
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for image in self.cache.take_dropped().into_iter().chain(self.panel.take_dropped()) {
            cx.drop_image(image, Some(window));
        }
        self.place(window, cx);
        if self.narrow {
            cx.defer_in(window, |this, window, cx| this.say_how_to_swipe(window, cx));
        }
        if self.document.out_of_step {
            cx.defer_in(window, Self::say_out_of_step);
        }
        let (from, to) = (self.area.left(), self.area.right());
        let middle = from + (self.area.size.width * self.split).round();
        for side in Side::BOTH {
            let (left, right) = match (self.solo(), side) {
                (Some(_), _) => (from, to),
                (None, Side::Source) => (from, middle),
                (None, Side::Translation) => (middle, to),
            };
            let bounds = Bounds { origin: point(left, self.area.top()), size: size(right - left, self.area.size.height) };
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
            self.scrolled_at = Some(Instant::now());
            self.hovered = None;
            self.page_bar.scrolled(window, cx);
            if self.floating.is_some() && !self.is_held(cx) {
                self.close_floating(window, cx);
            }
        }
        let layouts = self.panes.each_ref().map(|pane| pane.read(cx).layout().clone());
        if let Some((side, top)) = self.sync.follow(scroll, layouts.each_ref()) {
            self.pane(side).clone().update(cx, |pane, cx| pane.scroll_to(top, cx));
        }
        self.last_scroll = self.panes.each_ref().map(|pane| pane.read(cx).scroll_top());
        self.report_page(cx);
        self.reach_goal(cx);
        self.show_edits(cx);
        self.light(cx);
    }

    /// Gives each pane its coloured areas.
    fn light(&mut self, cx: &mut Context<Self>) {
        let colors = ReaderColors::of(cx);
        let mut marks = self.highlight_marks(&colors, cx);
        marks[self.find.side().index()].extend(self.find.marks(&colors));
        let mut spotlight = [None; 2];
        if self.solo().is_none() {
            let active = self.active().is_some();
            let quote = self.target().and_then(|target| target.quote.clone());
            if let Some(paragraph) = self.linked().and_then(|id| self.map.get(id)).cloned() {
                for side in Side::BOTH {
                    // Selected text shows its own colour on the side it is on.
                    if matches!(&self.floating, Some(Floating::Bar(target)) if target.side == side) {
                        continue;
                    }
                    let boxes = match &quote {
                        // Only the sentences that match the selected words.
                        Some(quote) => self.counterpart(quote.clone(), cx),
                        None => self.shown_boxes(&paragraph, side, cx),
                    };
                    if self.card_paragraph().is_some() {
                        spotlight[side.index()] = union(&boxes).map(|b| (paragraph.page, b));
                    }
                    let color = if active { colors.link_pair } else { colors.link_pair.opacity(0.6) };
                    marks[side.index()].push(Mark { page: paragraph.page, boxes, color, uncertain: false });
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
        if self.solo().is_some() {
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

    fn divider(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let share = self.split;
        div()
            .id("split")
            .absolute()
            .top(self.area.top())
            .h(self.area.size.height)
            .left(self.area.left() + (self.area.size.width * share).round())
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
            Some(Floating::Explain(target)) => self.explain_card(&target, cx),
            None => None,
        };
        let panes = self.visible_sides().map(|side| {
            let pane = self.pane(side).clone();
            let content = if side == Side::Translation && !self.document.is_translated() { self.no_translation(cx) } else { pane.clone().into_any_element() };
            div()
                .id(("side", side.index()))
                .w(pane.read(cx).bounds().size.width)
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .child(self.head(side, cx))
                .child(
                    div()
                        .id(("pages", side.index()))
                        .flex_1()
                        .min_h_0()
                        .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| this.pinch(side, event, cx)))
                        .child(content),
                )
        });
        let panes: Vec<_> = panes.collect();
        let area = self.area;
        let desk = ReaderColors::of(cx).desk;
        div()
            .id("reader")
            .key_context("Reader")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().foreground)
            .when(!self.focus_mode, |this| this.child(self.title_bar(cx)))
            .child(
                div()
                    .id("reading-area")
                    .absolute()
                    .left(area.left())
                    .top(area.top() - px(HEAD))
                    .w(area.size.width)
                    .h(area.size.height + px(HEAD))
                    .flex()
                    .overflow_hidden()
                    .bg(desk)
                    .when(!self.focus_mode && !self.narrow, |this| this.rounded(cx.theme().radius_lg))
                    .on_scroll(cx.listener(|this, event, window, cx| this.swiped(event, window, cx)))
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.pointer_moved(event.position, cx)))
                    .children(panes),
            )
            .children(self.thread(cx))
            .when(self.solo().is_none(), |this| this.child(self.divider(cx)))
            .children(self.page_bar(window, cx))
            .children(self.focus_exit(cx))
            .when(!self.focus_mode, |this| this.child(self.sidebar(window, cx)))
            .children(self.first_hint(cx))
            .children(floating)
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<SplitDrag>, _, cx| {
                let (at, area) = (event.event.position.x, this.area);
                this.set_split((at - area.left()) / area.size.width, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(ZOOM_STEP, this.leading_side(), None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(1.0 / ZOOM_STEP, this.leading_side(), None, cx)))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| this.zoom_fit(cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &MarkSelection, window, cx| this.mark(this.last_color, window, cx)))
            .on_action(cx.listener(|this, _: &WriteNote, window, cx| this.write_note(window, cx)))
            .on_action(cx.listener(|this, _: &Explain, window, cx| this.explain(window, cx)))
            .on_action(cx.listener(|this, _: &AskAi, window, cx| this.open_chat(None, window, cx)))
            .on_action(cx.listener(|this, _: &SaveNote, window, cx| this.save_note(window, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.turn_page(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.turn_page(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleSync, _, cx| this.set_sync(!this.sync.enabled(), cx)))
            .on_action(cx.listener(|this, _: &ShowBoth, _, cx| this.show_side(None, cx)))
            .on_action(cx.listener(|this, _: &ShowSource, _, cx| this.toggle_solo(Side::Source, cx)))
            .on_action(cx.listener(|this, _: &ShowTranslation, _, cx| this.toggle_solo(Side::Translation, cx)))
            .on_action(cx.listener(|this, _: &FocusMode, _, cx| this.set_focus_mode(!this.focus_mode, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.set_focus_mode(false, cx);
                this.panel.toggle(cx);
            }))
            .on_action(cx.listener(|this, _: &FindInDocument, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(true, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_step(false, cx)))
            .on_action(cx.listener(|this, _: &SaveTranslation, window, cx| this.save_copy(window, cx)))
    }
}
