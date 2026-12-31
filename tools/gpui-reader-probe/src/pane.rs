//! One scrolled PDF: shows its pages, draws them in the background, and turns mouse input into selections and clicks.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::base::{AutoScroll, VirtualListScrollHandle, v_virtual_list};
use gpui_kit::component::{ActiveTheme as _, scroll::Scrollbar};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, EventEmitter, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels,
    Point, SharedString, Size, Task, Window, canvas, div, img, point, px, size,
};

use crate::Side;
use crate::document::{Document, PageInfo, TextSelection};
use crate::geometry::{PageBox, ScreenRect};
use crate::layout::{PageLayout, PagePoint, PageSize, ReadingPosition, Zoom};
use crate::page_cache::{PageCache, Picture};
use crate::theme::ReaderColors;

/// The pointer may move this far between press and release and still be a click.
const CLICK_SLOP: f32 = 4.0;

/// Pages are redrawn at a new scale once it has not changed for this long; until then the old pictures are stretched.
const SETTLE: Duration = Duration::from_millis(120);

/// Pages next to the ones in view are drawn ahead only when their pictures are small: large ones would push out pages in view.
const AHEAD_MAX_BYTES: f32 = 16e6;

#[derive(Clone, Debug)]
pub enum PaneEvent {
    /// The mouse went down on the pages.
    Pressed,
    Clicked { at: PagePoint },
    /// A drag or a double click selected text.
    Selected,
    /// The page point under a resting or moving pointer; `None` when it is not over a page or a button is down.
    Hovered(Option<PagePoint>),
}

/// A coloured area over a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub page: usize,
    /// On the displayed page.
    pub boxes: Vec<PageBox>,
    pub color: Hsla,
}

enum State {
    Empty,
    Loading,
    Failed(SharedString),
    Open(Document),
}

struct Job {
    page: usize,
    cancelled: Arc<AtomicBool>,
    _task: Task<()>,
}

struct Drag {
    from: PagePoint,
    pressed_at: Point<Pixels>,
    moved: bool,
}

pub struct Pane {
    side: Side,
    state: State,
    zoom: Zoom,
    bounds: Bounds<Pixels>,
    layout: PageLayout,
    slots: Rc<Vec<Size<Pixels>>>,
    widest: usize,
    scroll: VirtualListScrollHandle,
    cache: PageCache,
    job: Option<Job>,
    failed: HashSet<usize>,
    settling: Option<Task<()>>,
    drag: Option<Drag>,
    selection: TextSelection,
    /// The newest selection asked for while an older one is being read.
    next_selection: Option<(PagePoint, PagePoint)>,
    selecting: Option<Task<()>>,
    auto_scroll: AutoScroll,
    marks: Vec<Mark>,
    /// Page and boxes that stay clear while everything else is veiled.
    spotlight: Option<(usize, PageBox)>,
}

impl EventEmitter<PaneEvent> for Pane {}

impl Pane {
    pub fn new(side: Side, cache: PageCache) -> Self {
        Self {
            side,
            state: State::Empty,
            zoom: Zoom::FitWidth,
            bounds: Bounds::default(),
            layout: PageLayout::new(&[], Zoom::FitWidth, (0.0, 0.0), 1.0),
            slots: Rc::default(),
            widest: 0,
            scroll: VirtualListScrollHandle::new(),
            cache,
            job: None,
            failed: HashSet::new(),
            settling: None,
            drag: None,
            selection: TextSelection::default(),
            next_selection: None,
            selecting: None,
            auto_scroll: AutoScroll::default(),
            marks: Vec::new(),
            spotlight: None,
        }
    }

    pub fn set_loading(&mut self, cx: &mut Context<Self>) {
        self.state = State::Loading;
        cx.notify();
    }

    pub fn set_document(&mut self, document: anyhow::Result<Document>, cx: &mut Context<Self>) {
        self.state = match document {
            Ok(document) => State::Open(document),
            Err(error) => State::Failed(format!("{error:#}").into()),
        };
        let sizes = self.sizes();
        self.widest = (0..sizes.len()).max_by(|a, b| sizes[*a].width.total_cmp(&sizes[*b].width)).unwrap_or(0);
        self.relayout((0.0, 0.0));
        cx.notify();
    }

    pub fn document(&self) -> Option<&Document> {
        match &self.state {
            State::Open(document) => Some(document),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<&SharedString> {
        match &self.state {
            State::Failed(error) => Some(error),
            _ => None,
        }
    }

    pub fn page_info(&self, page: usize) -> Option<PageInfo> {
        self.document()?.pages().get(page).copied()
    }

    pub fn layout(&self) -> &PageLayout {
        &self.layout
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    fn sizes(&self) -> Vec<PageSize> {
        self.document().map(|d| d.pages().iter().map(|p| p.size).collect()).unwrap_or_default()
    }

    /// Where the pane is in the window. The reader gives it before every frame, so pages never lag behind a resize.
    pub fn set_frame(&mut self, bounds: Bounds<Pixels>, device_scale: f32, cx: &mut Context<Self>) {
        self.bounds = bounds;
        let viewport = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        if viewport != self.layout.viewport() || device_scale != self.layout.device_scale() {
            let was = self.layout.zoom();
            self.relayout_in(viewport, device_scale, (0.0, 0.0));
            if self.layout.zoom() != was {
                self.settle(cx);
            }
        }
    }

    /// `anchor` is the point of the pane (from its top left corner) whose content stays in place.
    pub fn set_zoom(&mut self, zoom: Zoom, anchor: (f32, f32), cx: &mut Context<Self>) {
        self.zoom = zoom;
        self.relayout(anchor);
        self.settle(cx);
        cx.notify();
    }

    fn relayout(&mut self, anchor: (f32, f32)) {
        self.relayout_in(self.layout.viewport(), self.layout.device_scale(), anchor);
    }

    fn relayout_in(&mut self, viewport: (f32, f32), device_scale: f32, anchor: (f32, f32)) {
        let layout = PageLayout::new(&self.sizes(), self.zoom, viewport, device_scale);
        let (x, y) = layout.keep_point(&self.layout, self.scroll_offset(), anchor);
        self.scroll.set_offset(point(px(-x), px(-y)));
        let last = layout.page_count().saturating_sub(1);
        self.slots = Rc::new(
            (0..layout.page_count())
                .map(|page| {
                    let below = if page == last { layout.gap() } else { 0.0 };
                    size(px(layout.content_width()), px(layout.slot_height(page) + below))
                })
                .collect(),
        );
        self.layout = layout;
    }

    fn settle(&mut self, cx: &mut Context<Self>) {
        self.settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            // Fails only when the pane is gone.
            let _ = this.update(cx, |this, cx| {
                this.settling = None;
                cx.notify();
            });
        }));
    }

    /// Scroll from the left and top of the content.
    fn scroll_offset(&self) -> (f32, f32) {
        let offset = self.scroll.offset();
        (-offset.x.as_f32(), -offset.y.as_f32())
    }

    pub fn scroll_top(&self) -> f32 {
        self.scroll_offset().1
    }

    pub fn scroll_to(&mut self, top: f32, cx: &mut Context<Self>) {
        let mut offset = self.scroll.offset();
        offset.y = px(-self.layout.clamp(top));
        self.scroll.set_offset(offset);
        cx.notify();
    }

    pub fn reading_page(&self) -> usize {
        self.layout.reading_page(self.scroll_top())
    }

    pub fn page_top(&self, page: usize) -> f32 {
        self.layout.scroll_to(ReadingPosition { page, fraction: 0.0 })
    }

    pub fn set_marks(&mut self, marks: Vec<Mark>, spotlight: Option<(usize, PageBox)>, cx: &mut Context<Self>) {
        if self.marks != marks || self.spotlight != spotlight {
            self.marks = marks;
            self.spotlight = spotlight;
            cx.notify();
        }
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn spotlight(&self) -> Option<(usize, PageBox)> {
        self.spotlight
    }

    pub fn selection(&self) -> &TextSelection {
        &self.selection
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection = TextSelection::default();
        self.next_selection = None;
        cx.notify();
    }

    fn point_at(&self, position: Point<Pixels>) -> PagePoint {
        let (x, y) = self.scroll_offset();
        let at = position - self.bounds.origin;
        self.layout.locate(at.x.as_f32() + x, at.y.as_f32() + y)
    }

    /// A box of a displayed page, in window coordinates. It may be outside the pane.
    pub fn on_screen(&self, page: usize, b: PageBox) -> Option<ScreenRect> {
        if page >= self.layout.page_count() {
            return None;
        }
        let [left, top, w, h] = self.layout.page_rect(page);
        let (x, y) = self.scroll_offset();
        let (left, top) = (left - x + self.bounds.left().as_f32(), top - y + self.bounds.top().as_f32());
        Some(ScreenRect { left: left + b[0] * w, top: top + b[1] * h, right: left + b[2] * w, bottom: top + b[3] * h })
    }

    /// The scroll that brings a box into view, or `None` when all of it is in view.
    pub fn reveal(&self, page: usize, b: PageBox) -> Option<f32> {
        if page >= self.layout.page_count() {
            return None;
        }
        let [_, top, _, h] = self.layout.page_rect(page);
        let (top, bottom, view) = (top + b[1] * h, top + b[3] * h, self.layout.viewport().1);
        let scroll = self.scroll_top();
        (top < scroll || bottom > scroll + view).then(|| self.layout.clamp(top - view * 0.25))
    }

    /// Draws at most one page at a time in this pane, always the one that matters most now, so a fast scroll leaves nothing behind.
    fn draw_next(&mut self, cx: &mut Context<Self>) {
        let State::Open(document) = &self.state else {
            return;
        };
        let count = self.layout.page_count();
        let visible = self.layout.visible(self.scroll_top());
        let pixels_per_point = self.layout.scale() * self.layout.device_scale();
        let small = |page: &usize| {
            let [_, _, w, h] = self.layout.page_rect(*page);
            w * h * self.layout.device_scale().powi(2) * 4.0 <= AHEAD_MAX_BYTES
        };
        let ahead = [visible.end, visible.start.wrapping_sub(1)].into_iter().filter(|p| *p < count && small(p));
        let wanted: Vec<usize> = visible.clone().chain(ahead).collect();
        if let Some(job) = &self.job {
            if wanted.contains(&job.page) {
                return;
            }
            job.cancelled.store(true, Ordering::Relaxed);
            self.job = None;
        }
        let settled = self.settling.is_none();
        let next = wanted.into_iter().find(|page| {
            !self.failed.contains(page)
                && self.cache.get(self.side, *page).is_none_or(|picture| settled && picture.scale != pixels_per_point)
        });
        let Some(page) = next else {
            return;
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let drawing = cx.background_spawn({
            let (document, cancelled) = (document.clone(), cancelled.clone());
            async move { document.picture(page, pixels_per_point, &cancelled) }
        });
        let task = cx.spawn(async move |this, cx| {
            let picture = drawing.await;
            // Fails only when the pane is gone.
            let _ = this.update(cx, |this, cx| {
                this.job = None;
                match picture {
                    Ok(Some(image)) => this.cache.insert(this.side, page, Picture { image, scale: pixels_per_point }),
                    Ok(None) => {}
                    Err(error) => {
                        eprintln!("{} page {}: {error:#}", this.side.label(), page + 1);
                        this.failed.insert(page);
                    }
                }
                cx.notify();
            });
        });
        self.job = Some(Job { page, cancelled, _task: task });
    }

    /// Whether every page in view has a picture at the current scale.
    pub fn is_drawn(&self) -> bool {
        let scale = self.layout.scale() * self.layout.device_scale();
        self.settling.is_none()
            && self.document().is_some()
            && self.layout.visible(self.scroll_top()).all(|page| {
                self.failed.contains(&page) || self.cache.get(self.side, page).is_some_and(|picture| picture.scale == scale)
            })
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let State::Open(document) = &self.state else {
            return;
        };
        cx.emit(PaneEvent::Pressed);
        let from = self.point_at(event.position);
        if event.click_count == 2 {
            self.drag = None;
            let word = cx.background_spawn({
                let document = document.clone();
                async move { document.word(from) }
            });
            self.selecting = Some(cx.spawn(async move |this, cx| {
                let word = word.await;
                let _ = this.update(cx, |this, cx| this.finish_reading(word, cx));
            }));
            return;
        }
        self.clear_selection(cx);
        self.drag = Some(Drag { from, pressed_at: event.position, moved: false });
    }

    fn mouse_move(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let distance = position - drag.pressed_at;
        drag.moved |= distance.x.as_f32().hypot(distance.y.as_f32()) > CLICK_SLOP;
        if !drag.moved {
            return;
        }
        let from = drag.from;
        self.auto_scroll.last_drag_position = Some(position);
        self.auto_scroll.set(AutoScroll::compute_delta(position.y, self.bounds), cx, |delta, this: &mut Self, cx| {
            this.scroll_to(this.scroll_top() + delta.as_f32(), cx);
            if let (Some(drag), Some(position)) = (&this.drag, this.auto_scroll.last_drag_position) {
                let (from, to) = (drag.from, this.point_at(position));
                this.read_selection(from, to, cx);
            }
        });
        let to = self.point_at(position);
        self.read_selection(from, to, cx);
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.auto_scroll.stop();
        if !drag.moved {
            if self.layout.is_on_page(drag.from) {
                cx.emit(PaneEvent::Clicked { at: drag.from });
            }
        } else if self.selecting.is_none() {
            cx.emit(PaneEvent::Selected);
        }
    }

    /// Reads the text between two points. While one read runs only the newest request waits, so a drag never queues up.
    pub fn read_selection(&mut self, from: PagePoint, to: PagePoint, cx: &mut Context<Self>) {
        if self.selecting.is_some() {
            self.next_selection = Some((from, to));
            return;
        }
        let Some(document) = self.document().cloned() else {
            return;
        };
        let reading = cx.background_spawn(async move { document.select(from, to) });
        self.selecting = Some(cx.spawn(async move |this, cx| {
            let selection = reading.await;
            let _ = this.update(cx, |this, cx| this.finish_reading(selection, cx));
        }));
    }

    fn finish_reading(&mut self, selection: anyhow::Result<TextSelection>, cx: &mut Context<Self>) {
        self.selecting = None;
        match selection {
            Ok(selection) => self.selection = selection,
            Err(error) => eprintln!("{}: cannot read the selected text: {error:#}", self.side.label()),
        }
        if let Some((from, to)) = self.next_selection.take() {
            self.read_selection(from, to, cx);
        } else if self.drag.is_none() {
            cx.emit(PaneEvent::Selected);
        }
        cx.notify();
    }

    fn slot(&self, page: usize, colors: &ReaderColors, selection: Hsla) -> AnyElement {
        let [left, top, w, h] = self.layout.page_rect(page);
        let slot_top = top - self.layout.gap();
        let area = |b: PageBox, color: Hsla| {
            div()
                .absolute()
                .left(px(b[0] * w))
                .top(px(b[1] * h))
                .w(px((b[2] - b[0]) * w))
                .h(px((b[3] - b[1]) * h))
                .bg(color)
        };
        let picture = self.cache.get(self.side, page);
        let marks = self.marks.iter().filter(|m| m.page == page).flat_map(|m| m.boxes.iter().map(|b| area(*b, m.color).rounded(px(2.0))));
        let selected = self.selection.parts.iter().filter(|(p, _)| *p == page).flat_map(|(_, boxes)| boxes.iter().map(|b| area(*b, selection)));
        let veil: Vec<PageBox> = match self.spotlight {
            None => Vec::new(),
            Some((lit, [x0, y0, x1, y1])) if lit == page => {
                vec![[0.0, 0.0, 1.0, y0], [0.0, y1, 1.0, 1.0], [0.0, y0, x0, y1], [x1, y0, 1.0, y1]]
            }
            Some(_) => vec![[0.0, 0.0, 1.0, 1.0]],
        };
        div()
            .relative()
            .w(px(self.layout.content_width()))
            .h(self.slots[page].height)
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top - slot_top))
                    .w(px(w))
                    .h(px(h))
                    .bg(colors.paper)
                    .overflow_hidden()
                    .children(picture.map(|p| img(p.image).size_full().object_fit(ObjectFit::Fill)))
                    .child(area([0.0, 0.0, 1.0, 1.0], colors.page_dim))
                    .children(marks)
                    .children(selected)
                    .children(veil.into_iter().map(|b| area(b, colors.veil)))
                    .when(self.failed.contains(&page), |this| {
                        this.child(div().absolute().inset_0().flex().items_center().justify_center().child("Không vẽ được trang này"))
                    }),
            )
            .into_any_element()
    }

    /// Moves and releases are followed in the whole window: a drag may leave the pane.
    fn follow_drag(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, _, window: &mut Window, _: &mut App| {
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.bubble() && event.dragging() {
                            this.update(cx, |this, cx| this.mouse_move(event.position, cx));
                        }
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && event.button == MouseButton::Left {
                        this.update(cx, |this, cx| this.mouse_up(cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw_next(cx);
        let colors = ReaderColors::of(cx);
        let content = match &self.state {
            State::Empty => div().into_any_element(),
            State::Loading => message("Đang mở file…".into(), cx),
            State::Failed(error) => message(error.clone(), cx),
            State::Open(_) => v_virtual_list(cx.entity(), "pages", self.slots.clone(), move |this, pages, _, cx| {
                let selection = cx.theme().selection;
                pages.map(|page| this.slot(page, &colors, selection)).collect()
            })
            .track_scroll(&self.scroll)
            .with_item_to_measure_index(self.widest)
            .into_any_element(),
        };
        div()
            .id(("pane", self.side.index()))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(colors.desk)
            .cursor_text()
            .child(content)
            .child(self.follow_drag(cx))
            .child(Scrollbar::vertical(&self.scroll))
            .child(Scrollbar::horizontal(&self.scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event, _, cx| this.mouse_down(event, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let at = this.point_at(event.position);
                let over = event.pressed_button.is_none() && this.document().is_some() && this.layout.is_on_page(at);
                cx.emit(PaneEvent::Hovered(over.then_some(at)));
            }))
            .on_hover(cx.listener(|_, over: &bool, _, cx| {
                if !over {
                    cx.emit(PaneEvent::Hovered(None));
                }
            }))
    }
}

fn message(text: SharedString, cx: &App) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .child(
            div()
                .max_w(px(420.0))
                .p(px(16.0))
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .child(text),
        )
        .into_any_element()
}
