//! One scrolled PDF: shows its pages, draws them in the background, and turns mouse input into selections and clicks.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::base::{AutoScroll, VirtualListScrollHandle, v_virtual_list};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, scroll::Scrollbar, v_flex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, EventEmitter, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels,
    Point, RenderImage, Rgba, SharedString, Size, Task, UnderlineStyle, Window, canvas, div, img, point, px, size,
};

use super::Side;
use super::document::{Document, MAX_PIXELS, PageInfo, TILE, TextSelection, UNDER_TILES_PIXELS};
use super::geometry::{PageBox, ScreenRect};
use super::layout::{PageLayout, PagePoint, PageSize, ReadingPosition, Zoom};
use super::outline::{Chapter, chapter_of};
use super::page_cache::{PageCache, Picture, Spot, Tile};
use super::preview;
use crate::edits::Marked;
use crate::page_set::PageSet;
use crate::theme::ReaderColors;
use crate::ui::{self, Button, SlowRead};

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
    /// The label of a paragraph whose edit was refused.
    Refused { id: String },
    /// The button on a page nobody translated yet.
    Translate { page: usize },
}

/// A translation that does not cover the whole document.
#[derive(Clone, Debug, PartialEq)]
pub struct Partial {
    pub translated: PageSet,
    /// Of the original, to name what is missing.
    pub chapters: Vec<Chapter>,
}

/// A coloured area over a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub page: usize,
    /// On the displayed page.
    pub boxes: Vec<PageBox>,
    pub color: Hsla,
    /// Has to be looked at: drawn with a dashed edge.
    pub uncertain: bool,
}

/// A paragraph whose edit is not in the PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct EditMark {
    /// Of the paragraph.
    pub id: String,
    pub page: usize,
    /// On the displayed page.
    pub boxes: Vec<PageBox>,
    pub marked: Option<Marked>,
    /// Drawn over the paragraph.
    pub text: Option<NewText>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewText {
    pub text: SharedString,
    /// Printed there now.
    pub now: SharedString,
    pub bold: bool,
}

/// How a new text looks, found out once for each.
struct Look {
    /// In points.
    size: f32,
    /// From the picture of this document; `None` while there was no picture.
    version: Option<u32>,
    paper: Rgba,
    ink: Rgba,
}

enum State {
    Empty,
    Loading,
    Failed(SharedString),
    Open(Document),
}

struct Job {
    spot: Spot,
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
    /// Counts the documents this pane has shown.
    version: u32,
    /// Where to go once the document is open.
    open_at: usize,
    partial: Option<Partial>,
    zoom: Zoom,
    bounds: Bounds<Pixels>,
    layout: PageLayout,
    slots: Rc<Vec<Size<Pixels>>>,
    widest: usize,
    scroll: VirtualListScrollHandle,
    cache: PageCache,
    job: Option<Job>,
    failed: HashSet<usize>,
    /// The last scale whose tiles were all there: they are stretched while the ones of a new scale are drawn.
    tiled_at: Option<f32>,
    settling: Option<Task<()>>,
    drag: Option<Drag>,
    selection: TextSelection,
    /// The newest selection asked for while an older one is being read.
    next_selection: Option<(PagePoint, PagePoint)>,
    selecting: Option<Task<()>>,
    auto_scroll: AutoScroll,
    marks: Vec<Mark>,
    edits: Vec<EditMark>,
    looks: HashMap<String, Look>,
    /// Page and boxes that stay clear while everything else is veiled.
    spotlight: Option<(usize, PageBox)>,
}

impl EventEmitter<PaneEvent> for Pane {}

impl Pane {
    pub fn new(side: Side, cache: PageCache) -> Self {
        Self {
            side,
            state: State::Empty,
            version: 0,
            open_at: 0,
            partial: None,
            zoom: Zoom::FitWidth,
            bounds: Bounds::default(),
            layout: PageLayout::new(&[], Zoom::FitWidth, (0.0, 0.0), 1.0),
            slots: Rc::default(),
            widest: 0,
            scroll: VirtualListScrollHandle::new(),
            cache,
            job: None,
            failed: HashSet::new(),
            tiled_at: None,
            settling: None,
            drag: None,
            selection: TextSelection::default(),
            next_selection: None,
            selecting: None,
            auto_scroll: AutoScroll::default(),
            marks: Vec::new(),
            edits: Vec::new(),
            looks: HashMap::new(),
            spotlight: None,
        }
    }

    pub fn set_loading(&mut self, cx: &mut Context<Self>) {
        self.state = State::Loading;
        cx.notify();
    }

    /// The page to show first, for a document that is still being opened.
    pub fn open_at(&mut self, page: usize) {
        self.open_at = page;
    }

    /// Shows a document, or why there is none. In place of an open one, the reader stays where it was, and the old pictures stay until the new
    /// pages are drawn.
    pub fn set_document(&mut self, document: anyhow::Result<Document>, cx: &mut Context<Self>) {
        let place = match &self.state {
            State::Open(_) => self.layout.position(self.scroll_top()),
            _ => ReadingPosition { page: self.open_at, fraction: 0.0 },
        };
        self.state = match document {
            Ok(document) => State::Open(document),
            Err(error) => State::Failed(format!("{error:#}").into()),
        };
        self.version += 1;
        self.stop_job();
        self.failed.clear();
        self.looks.clear();
        self.selecting = None;
        self.drag = None;
        self.clear_selection(cx);
        let sizes = self.sizes();
        self.widest = (0..sizes.len()).max_by(|a, b| sizes[*a].width.total_cmp(&sizes[*b].width)).unwrap_or(0);
        self.relayout((0.0, 0.0));
        self.scroll_to(self.layout.scroll_to(place), cx);
    }

    /// `None` when every page is translated.
    pub fn set_partial(&mut self, partial: Option<Partial>, cx: &mut Context<Self>) {
        if self.partial != partial {
            self.partial = partial;
            cx.notify();
        }
    }

    pub fn partial(&self) -> Option<&Partial> {
        self.partial.as_ref()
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

    pub fn set_edits(&mut self, edits: Vec<EditMark>, cx: &mut Context<Self>) {
        if self.edits != edits {
            self.edits = edits;
            self.looks.clear();
            cx.notify();
        }
    }

    pub fn edits(&self) -> &[EditMark] {
        &self.edits
    }

    /// Finds the size and the colours for the new texts on a page.
    fn look_at_edits(&mut self, page: usize, window: &Window) {
        let Some(info) = self.page_info(page) else { return };
        let picture = self.cache.page(self.side, page).filter(|picture| picture.version == self.version);
        for edit in self.edits.iter().filter(|edit| edit.page == page) {
            let (Some(new), Some(b)) = (&edit.text, edit.boxes.first()) else { continue };
            let known = self.looks.get(&edit.id);
            if known.is_some_and(|look| look.version == Some(self.version) || picture.is_none()) {
                continue;
            }
            let (width, height) = ((b[2] - b[0]) * info.size.width, (b[3] - b[1]) * info.size.height);
            let size = known.map_or_else(|| preview::size(&new.now, &new.text, new.bold, width, height, window), |look| look.size);
            let (paper, ink) = preview::paper_and_ink(picture.iter().flat_map(|picture| pixels_in(&picture.image, *b)));
            self.looks.insert(edit.id.clone(), Look { size, version: picture.as_ref().map(|picture| picture.version), paper, ink });
        }
    }

    /// The new texts and the lines under changed paragraphs of a page.
    fn drawn_edits(&self, page: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let [_, _, w, h] = self.layout.page_rect(page);
        let place = |b: &PageBox| div().absolute().left(px(b[0] * w)).top(px(b[1] * h)).w(px((b[2] - b[0]) * w)).h(px((b[3] - b[1]) * h));
        let mut drawn = Vec::new();
        for edit in self.edits.iter().filter(|edit| edit.page == page) {
            if let (Some(new), Some(b), Some(look)) = (&edit.text, edit.boxes.first(), self.looks.get(&edit.id)) {
                let size = look.size * self.layout.scale();
                let font = preview::text_font(new.bold);
                let text = place(b)
                    .overflow_hidden()
                    .bg(look.paper)
                    .text_color(look.ink)
                    .font_family(font.family)
                    .font_weight(font.weight)
                    .text_size(px(size))
                    .line_height(px(size * preview::LINE))
                    .child(new.text.clone());
                drawn.push(text.into_any_element());
            }
            let Some(marked) = edit.marked else { continue };
            let color = if marked == Marked::Refused { cx.theme().danger } else { cx.theme().primary };
            for b in &edit.boxes {
                let line = match marked {
                    Marked::Edited => place(b).border_b_1().border_dashed().border_color(color).into_any_element(),
                    Marked::Refused => place(b).child(wavy_line(color)).into_any_element(),
                };
                drawn.push(line);
            }
            if marked == Marked::Refused
                && let Some(b) = edit.boxes.first()
            {
                let id = edit.id.clone();
                // Over the paragraph; a page starts too close to its top edge for some.
                let label = div()
                    .id(SharedString::from(format!("refused-{id}")))
                    .test_support()
                    .absolute()
                    .left(px(b[0] * w))
                    .top(px((b[1] * h - 18.0).max(0.0)))
                    .px_1()
                    .rounded(px(4.0))
                    .bg(color)
                    .text_xs()
                    .text_color(cx.theme().background)
                    .cursor_pointer()
                    .child("Bị từ chối")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(PaneEvent::Refused { id: id.clone() })));
                drawn.push(label.into_any_element());
            }
        }
        drawn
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

    fn whole(&self, page: usize) -> Spot {
        Spot { side: self.side, page, tile: None }
    }

    fn pixels(&self, page: usize) -> f32 {
        let [_, _, w, h] = self.layout.page_rect(page);
        w * h * self.layout.device_scale().powi(2)
    }

    /// Pixels per PDF point on this display.
    fn device_pixels(&self) -> f32 {
        self.layout.scale() * self.layout.device_scale()
    }

    /// The tiles of a page in view at `scale`, none when one picture is enough.
    fn tiles(&self, page: usize, scale: f32) -> Vec<Spot> {
        if self.pixels(page) <= MAX_PIXELS {
            return Vec::new();
        }
        let [left, top, w, h] = self.layout.page_rect(page);
        let (x, y) = self.scroll_offset();
        let (width, height) = self.layout.viewport();
        // A tile in logical pixels, stretched when it belongs to another scale.
        let tile = TILE as f32 * self.layout.scale() / scale;
        let span = |from: f32, to: f32, end: f32| {
            let (from, to) = (from.max(0.0), to.min(end));
            if to <= from { 0..0 } else { (from / tile) as u32..(to / tile).ceil() as u32 }
        };
        let (columns, rows) = (span(x - left, x - left + width, w), span(y - top, y - top + height, h));
        rows.flat_map(|row| columns.clone().map(move |column| (column, row)))
            .map(|(column, row)| Spot { side: self.side, page, tile: Some(Tile::new(scale, column, row)) })
            .collect()
    }

    pub fn tiles_in_view(&self) -> usize {
        self.layout.visible(self.scroll_top()).map(|page| self.tiles(page, self.device_pixels()).len()).sum()
    }

    /// The scale to draw a whole page at.
    fn whole_scale(&self, page: usize) -> f32 {
        let pixels = self.pixels(page);
        if pixels <= MAX_PIXELS { self.device_pixels() } else { self.device_pixels() * (UNDER_TILES_PIXELS / pixels).sqrt() }
    }

    /// Whether there is a picture as sharp as this place asks for.
    fn is_sharp(&self, spot: Spot) -> bool {
        self.cache.get(spot).is_some_and(|picture| {
            let under_tiles = spot.tile.is_none() && self.pixels(spot.page) > MAX_PIXELS;
            let wanted = self.whole_scale(spot.page);
            picture.version == self.version && (spot.tile.is_some() || picture.scale == wanted || under_tiles && picture.scale > wanted)
        })
    }

    fn stop_job(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Draws at most one picture at a time in this pane, always the one that matters most now, so a fast scroll leaves nothing behind.
    fn draw_next(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document().cloned() else {
            return;
        };
        let count = self.layout.page_count();
        let visible = self.layout.visible(self.scroll_top());
        let small = |page: &usize| self.pixels(*page) * 4.0 <= AHEAD_MAX_BYTES;
        let ahead: Vec<usize> = [visible.end, visible.start.wrapping_sub(1)].into_iter().filter(|p| *p < count && small(p)).collect();
        let settled = self.settling.is_none();
        let tiles: Vec<Spot> = visible.clone().flat_map(|page| self.tiles(page, self.device_pixels())).collect();
        if !tiles.is_empty() && tiles.iter().all(|tile| self.is_sharp(*tile)) {
            self.tiled_at = Some(self.device_pixels());
        }
        let mut wanted: Vec<Spot> = visible.clone().map(|page| self.whole(page)).collect();
        if settled {
            wanted.extend(tiles);
        }
        wanted.extend(ahead.into_iter().map(|page| self.whole(page)));
        if let Some(job) = &self.job {
            if wanted.contains(&job.spot) {
                return;
            }
            self.stop_job();
        }
        let next = wanted.into_iter().find(|spot| {
            let any = self.cache.get(*spot).is_some_and(|picture| picture.version == self.version);
            !self.failed.contains(&spot.page) && if settled { !self.is_sharp(*spot) } else { !any }
        });
        let Some(spot) = next else {
            return;
        };
        let scale = spot.tile.map_or_else(|| self.whole_scale(spot.page), |tile| tile.scale());
        let cancelled = Arc::new(AtomicBool::new(false));
        let drawing = cx.background_spawn({
            let cancelled = cancelled.clone();
            async move {
                match spot.tile {
                    Some(tile) => document.tile(spot.page, tile, &cancelled),
                    None => document.picture(spot.page, scale, &cancelled),
                }
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let picture = drawing.await;
            // Fails only when the pane is gone.
            let _ = this.update(cx, |this, cx| {
                this.job = None;
                match picture {
                    Ok(Some(image)) => this.cache.insert(spot, Picture { image, scale, version: this.version }),
                    Ok(None) => {}
                    Err(error) => {
                        eprintln!("{} page {}: {error:#}", this.side.label(), spot.page + 1);
                        this.failed.insert(spot.page);
                    }
                }
                cx.notify();
            });
        });
        self.job = Some(Job { spot, cancelled, _task: task });
    }

    /// Whether everything in view has a picture at the current scale.
    pub fn is_drawn(&self) -> bool {
        self.settling.is_none()
            && self.document().is_some()
            && self.layout.visible(self.scroll_top()).filter(|page| !self.failed.contains(page)).all(|page| {
                self.is_sharp(self.whole(page)) && self.tiles(page, self.device_pixels()).into_iter().all(|tile| self.is_sharp(tile))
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

    /// The tiles there are for a page, the ones of the scale before under the ones of now.
    fn tile_images(&self, page: usize) -> Vec<AnyElement> {
        let now = self.device_pixels();
        let before = self.tiled_at.filter(|scale| *scale != now);
        let mut images = Vec::new();
        for scale in before.into_iter().chain([now]) {
            let stretch = self.layout.scale() / scale;
            for spot in self.tiles(page, scale) {
                let (Some(tile), Some(picture)) = (spot.tile, self.cache.get(spot)) else {
                    continue;
                };
                let size = picture.image.size(0);
                let length = |pixels: i32| px(pixels as f32 * stretch);
                let image = img(picture.image)
                    .absolute()
                    .left(px((tile.column * TILE) as f32 * stretch))
                    .top(px((tile.row * TILE) as f32 * stretch))
                    .w(length(size.width.0))
                    .h(length(size.height.0))
                    .object_fit(ObjectFit::Fill);
                images.push(image.into_any_element());
            }
        }
        images
    }

    /// Over a page that shows the original because nobody translated it yet.
    fn untranslated(&self, page: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let partial = self.partial.as_ref().filter(|partial| !partial.translated.has(page))?;
        let chapter = chapter_of(&partial.chapters, page);
        let title = chapter.map_or_else(|| format!("Trang {}", page + 1), |chapter| chapter.title.clone());
        let (text, action) = match chapter {
            Some(_) => ("Chương này chưa dịch", "Dịch chương này"),
            None => ("Trang này chưa dịch", "Dịch trang này"),
        };
        let theme = cx.theme();
        let card = v_flex()
            .id(("untranslated", page)).test_support()
            .occlude()
            .max_w(px(320.0))
            .items_center()
            .gap(px(6.0))
            .p(px(16.0))
            .rounded(theme.radius_lg)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow(ui::floating(cx))
            .child(div().text_center().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(theme.muted_foreground).child(text))
            .child(Button::new(("translate-page", page)).outline().small().label(action).on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(PaneEvent::Translate { page });
            })));
        Some(div().absolute().inset_0().flex().items_center().justify_center().p(px(12.0)).child(card).into_any_element())
    }

    fn slot(&self, page: usize, colors: &ReaderColors, selection: Hsla, cx: &mut Context<Self>) -> AnyElement {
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
        let picture = self.cache.page(self.side, page);
        let uncertain = cx.theme().danger;
        let marks = self.marks.iter().filter(|m| m.page == page).flat_map(|m| m.boxes.iter().map(|b| area(*b, m.color).rounded(px(2.0)).when(m.uncertain, |area| area.border_1().border_dashed().border_color(uncertain))));
        let selected = self.selection.parts.iter().filter(|part| part.page == page).flat_map(|part| part.boxes.iter().map(|b| area(*b, selection)));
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
                    .children(self.tile_images(page))
                    .children(self.drawn_edits(page, cx))
                    .child(area([0.0, 0.0, 1.0, 1.0], colors.page_dim))
                    .children(marks)
                    .children(selected)
                    .children(veil.into_iter().map(|b| area(b, colors.veil)))
                    .when(self.failed.contains(&page), |this| {
                        this.child(div().absolute().inset_0().flex().items_center().justify_center().child("Không vẽ được trang này"))
                    })
                    .children(self.untranslated(page, cx)),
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
            State::Loading => message(v_flex().gap_2().child("Đang mở file…").child(SlowRead::new("pane-slow")).into_any_element(), cx),
            State::Failed(error) => message(error.clone().into_any_element(), cx),
            State::Open(_) => v_virtual_list(cx.entity(), "pages", self.slots.clone(), move |this, pages, window, cx| {
                let selection = cx.theme().selection;
                pages.clone().for_each(|page| this.look_at_edits(page, window));
                pages.map(|page| this.slot(page, &colors, selection, cx)).collect()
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

/// The pixels of a part of a picture, blue first. A few thousand are plenty, whatever the zoom.
fn pixels_in(image: &RenderImage, b: PageBox) -> impl Iterator<Item = [u8; 3]> + use<> {
    let size = image.size(0);
    let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
    let at = |share: f32, length: usize| ((share.clamp(0.0, 1.0) * length as f32) as usize).min(length);
    let (x, y) = (at(b[0], width)..at(b[2], width), at(b[1], height)..at(b[3], height));
    let step = ((x.len() * y.len()) as f32 / 20_000.0).sqrt().ceil().max(1.0) as usize;
    let bytes = image.as_bytes(0).unwrap_or_default();
    let pixels: Vec<[u8; 3]> = y
        .step_by(step)
        .flat_map(|y| x.clone().step_by(step).map(move |x| (y * width + x) * 4))
        .filter_map(|i| bytes.get(i..i + 3)?.try_into().ok())
        .collect();
    pixels.into_iter()
}

fn wavy_line(color: Hsla) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        window.paint_underline(bounds.bottom_left(), bounds.size.width, &UnderlineStyle { thickness: px(1.5), color: Some(color), wavy: true });
    };
    canvas(|_, _, _| (), paint).size_full()
}

fn message(content: AnyElement, cx: &App) -> AnyElement {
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
                .child(content),
        )
        .into_any_element()
}
