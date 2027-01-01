//! Where the pages of one pane are, at one scale. All lengths are logical pixels; a scroll position is the distance from the top of the
//! content to the top of the viewport, never negative.

/// Space above every page, below the last one and beside the widest one.
pub const GAP: f32 = 10.0;

/// Logical pixels per PDF point at 100%.
pub const POINT: f32 = 96.0 / 72.0;

pub const ZOOM_MIN: f32 = 0.25;
pub const ZOOM_MAX: f32 = 5.0;
pub const ZOOM_STEP: f32 = 1.1;

/// Size of a page in PDF points, as displayed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// The widest page fills the pane.
    FitWidth,
    /// 1.0 is 100%.
    Factor(f32),
}

/// Reading position: a page and the fraction of it above the viewport's top, the same in both panes whatever their zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadingPosition {
    pub page: usize,
    pub fraction: f32,
}

/// A point of a page: PDF points from the page's top left corner. May lie outside the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PagePoint {
    pub page: usize,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageLayout {
    sizes: Vec<PageSize>,
    zoom: f32,
    viewport: (f32, f32),
    device_scale: f32,
    /// Tops of the slots; a slot is the gap above a page and the page. One more entry holds the end of the content.
    tops: Vec<f32>,
    content_width: f32,
}

impl PageLayout {
    /// `device_scale` is the number of device pixels per logical pixel: slots end on device pixels, like the list that shows them.
    pub fn new(sizes: &[PageSize], zoom: Zoom, viewport: (f32, f32), device_scale: f32) -> Self {
        let widest = sizes.iter().map(|s| s.width).fold(1.0, f32::max);
        let zoom = match zoom {
            Zoom::FitWidth => (viewport.0 - 2.0 * GAP) / (widest * POINT),
            Zoom::Factor(f) => f,
        }
        .clamp(ZOOM_MIN, ZOOM_MAX);
        let snap = |v| snap(v, device_scale);
        let mut tops = Vec::with_capacity(sizes.len() + 1);
        let mut top = 0.0;
        for size in sizes {
            tops.push(top);
            top += snap(GAP) + snap(size.height * POINT * zoom);
        }
        tops.push(top);
        let content_width = (widest * POINT * zoom + 2.0 * GAP).max(viewport.0);
        Self { sizes: sizes.to_vec(), zoom, viewport, device_scale, tops, content_width }
    }

    pub fn page_count(&self) -> usize {
        self.sizes.len()
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Logical pixels per PDF point.
    pub fn scale(&self) -> f32 {
        self.zoom * POINT
    }

    pub fn viewport(&self) -> (f32, f32) {
        self.viewport
    }

    pub fn content_width(&self) -> f32 {
        self.content_width
    }

    pub fn device_scale(&self) -> f32 {
        self.device_scale
    }

    /// The gap as it is on this display.
    pub fn gap(&self) -> f32 {
        snap(GAP, self.device_scale)
    }

    /// The gap below the last page is not part of a slot.
    pub fn content_height(&self) -> f32 {
        self.end() + self.gap()
    }

    fn end(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    pub fn slot_height(&self, page: usize) -> f32 {
        self.tops[page + 1] - self.tops[page]
    }

    /// Left, top, width and height of a page in the content, on device pixels: a page picture is drawn pixel for pixel.
    pub fn page_rect(&self, page: usize) -> [f32; 4] {
        let size = self.sizes[page];
        let snap = |v| snap(v, self.device_scale);
        let (w, h) = (snap(size.width * self.scale()), snap(size.height * self.scale()));
        [snap((self.content_width - w) / 2.0), self.tops[page] + self.gap(), w, h]
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.viewport.1).max(0.0)
    }

    pub fn clamp(&self, scroll: f32) -> f32 {
        scroll.clamp(0.0, self.max_scroll())
    }

    /// The page whose slot holds content height `y`; the first or last page outside the content.
    pub fn page_at(&self, y: f32) -> usize {
        self.tops.partition_point(|top| *top <= y).clamp(1, self.sizes.len().max(1)) - 1
    }

    pub fn position(&self, scroll: f32) -> ReadingPosition {
        if self.sizes.is_empty() {
            return ReadingPosition { page: 0, fraction: 0.0 };
        }
        let page = self.page_at(scroll);
        ReadingPosition { page, fraction: ((scroll - self.tops[page]) / self.slot_height(page)).clamp(0.0, 0.9999) }
    }

    /// The scroll that shows `position`, within the content. A page this document does not have counts as its last.
    pub fn scroll_to(&self, position: ReadingPosition) -> f32 {
        let Some(last) = self.sizes.len().checked_sub(1) else {
            return 0.0;
        };
        let page = position.page.min(last);
        self.clamp(self.tops[page] + position.fraction * self.slot_height(page))
    }

    /// Pages that touch the viewport.
    pub fn visible(&self, scroll: f32) -> std::ops::Range<usize> {
        if self.sizes.is_empty() {
            return 0..0;
        }
        self.page_at(scroll)..self.page_at(scroll + self.viewport.1) + 1
    }

    /// The page the reader is on: the one across a third of the viewport, or the last one at the end of the document.
    pub fn reading_page(&self, scroll: f32) -> usize {
        if self.max_scroll() > 0.0 && scroll >= self.max_scroll() - 2.0 {
            return self.sizes.len().saturating_sub(1);
        }
        self.page_at(scroll + self.viewport.1 / 3.0)
    }

    /// The nearest page to a point of the content, and the point in it.
    pub fn locate(&self, x: f32, y: f32) -> PagePoint {
        let page = self.page_at(y);
        let [left, top, ..] = self.page_rect(page);
        PagePoint { page, x: (x - left) / self.scale(), y: (y - top) / self.scale() }
    }

    /// Where a point of a page is in the content.
    pub fn place(&self, p: PagePoint) -> (f32, f32) {
        let [left, top, ..] = self.page_rect(p.page);
        (left + p.x * self.scale(), top + p.y * self.scale())
    }

    pub fn is_on_page(&self, p: PagePoint) -> bool {
        self.sizes.get(p.page).is_some_and(|s| p.x >= 0.0 && p.y >= 0.0 && p.x <= s.width && p.y <= s.height)
    }

    /// Scroll offsets (x, y) after `self` replaces `old`, so that what was at `anchor` in the viewport stays there.
    pub fn keep_point(&self, old: &PageLayout, scroll: (f32, f32), anchor: (f32, f32)) -> (f32, f32) {
        if self.sizes.is_empty() || old.sizes.is_empty() {
            return (0.0, 0.0);
        }
        let point = old.locate(scroll.0 + anchor.0, scroll.1 + anchor.1);
        // Another document may have fewer pages.
        let (x, y) = self.place(PagePoint { page: point.page.min(self.sizes.len() - 1), ..point });
        ((x - anchor.0).clamp(0.0, self.content_width - self.viewport.0), self.clamp(y - anchor.1))
    }
}

fn snap(v: f32, device_scale: f32) -> f32 {
    (v * device_scale).round() / device_scale
}
