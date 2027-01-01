//! The straightened coordinates of a tilted scan. Contents pages are read and laid out in them; only erasing and drawing go back to the page.

use mupdf::{Point, Rect};

use crate::drawing::PageText;
use crate::drawing::page_text::Line;

/// Radians, about 0.17 degrees. Less counts as straight.
const MIN_SKEW: f32 = 0.003;

/// Turned by `angle` (radians, the direction of the lines of text) around `center`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub angle: f32,
    pub center: Point,
}

impl Frame {
    /// The coordinates of the page itself.
    pub const STRAIGHT: Self = Self { angle: 0.0, center: Point { x: 0.0, y: 0.0 } };

    /// The usual direction of the lines on a page; scans are often tilted by 0.2 to 2 degrees.
    pub fn of_page(text: &PageText, page: &Rect) -> Self {
        let is_line = |line: &&Line| line.text().trim().chars().count() >= 4 && line.direction.x > 0.9;
        let angles = text.lines.iter().filter(is_line).map(|line| line.direction.y.atan2(line.direction.x));
        let angle = super::median(angles.collect()).filter(|angle| angle.abs() >= MIN_SKEW).unwrap_or(0.0);
        Self { angle, center: Point::new((page.x1 - page.x0) / 2.0, (page.y1 - page.y0) / 2.0) }
    }

    pub fn is_tilted(&self) -> bool {
        self.angle != 0.0
    }

    pub fn to_straight(&self, point: Point) -> Point {
        let (sin, cos) = self.angle.sin_cos();
        let (x, y) = (point.x - self.center.x, point.y - self.center.y);
        Point::new(self.center.x + x * cos + y * sin, self.center.y - x * sin + y * cos)
    }

    pub fn to_page(&self, point: Point) -> Point {
        let (sin, cos) = self.angle.sin_cos();
        let (x, y) = (point.x - self.center.x, point.y - self.center.y);
        Point::new(self.center.x + x * cos - y * sin, self.center.y + x * sin + y * cos)
    }

    /// The upright box on the page around a box of these coordinates.
    pub fn box_on_page(&self, area: &Rect) -> Rect {
        let corners = [(area.x0, area.y0), (area.x1, area.y0), (area.x0, area.y1), (area.x1, area.y1)];
        let corners = corners.map(|(x, y)| self.to_page(Point::new(x, y)));
        let least = |of: fn(&Point) -> f32| corners.iter().map(of).fold(f32::INFINITY, f32::min);
        let most = |of: fn(&Point) -> f32| corners.iter().map(of).fold(f32::NEG_INFINITY, f32::max);
        Rect::new(least(|point| point.x), least(|point| point.y), most(|point| point.x), most(|point| point.y))
    }
}
