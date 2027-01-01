//! Reading what a page of a PDF shows, and drawing on it: what every step that repairs or redraws pages works with.
//!
//! All places are in points from the top left corner of the page as a reader shows it, so they also fit a page that is stored turned.

pub mod canvas;
pub mod erase;
pub mod faces;
pub mod page_swap;
pub mod page_text;
pub mod tilted_box;

use mupdf::{Point, Rect};

pub use canvas::{Canvas, Run};
pub use faces::{Face, Faces, wrap};
pub use page_text::{PageText, Span};

/// `rect` with each side moved out by `x` or `y`; in, when they are negative.
pub fn grown(rect: Rect, x: f32, y: f32) -> Rect {
    Rect::new(rect.x0 - x, rect.y0 - y, rect.x1 + x, rect.y1 + y)
}

pub fn middle(rect: &Rect) -> Point {
    Point::new((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0)
}

pub fn area(rect: &Rect) -> f32 {
    (rect.x1 - rect.x0).max(0.0) * (rect.y1 - rect.y0).max(0.0)
}

/// Whether the two share more than an edge.
pub fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

/// Whether `inner` lies in `outer`; touching the edge counts.
pub fn holds(outer: &Rect, inner: &Rect) -> bool {
    outer.x0 <= inner.x0 && outer.y0 <= inner.y0 && inner.x1 <= outer.x1 && inner.y1 <= outer.y1
}

pub fn holds_point(outer: &Rect, point: Point) -> bool {
    outer.x0 <= point.x && point.x <= outer.x1 && outer.y0 <= point.y && point.y <= outer.y1
}
