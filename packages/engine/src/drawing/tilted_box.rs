//! A line of text that may run slantwise. What reads text in images gives an upright box around each line; for a slanted label that box is
//! far taller than the text, so the four corners of the text itself travel with it.

use mupdf::{Point, Quad, Rect};

/// Degrees. A flatter line is handled as a level one.
pub const MIN_TILT: f32 = 2.0;
/// The slope must add this part of the text's height to the upright box: the uncertain corners of a short word do not.
const MIN_RISE: f32 = 0.15;
/// Degrees. A steeper line is upright text, for which the upright box does.
pub const MAX_TILT: f32 = 75.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TiltedBox {
    /// The upright box.
    pub bounds: Rect,
    /// The corners of the text itself, when it runs slantwise.
    pub quad: Option<Quad>,
}

impl TiltedBox {
    /// Keeps `quad` only when the line is slanted.
    pub fn new(bounds: Rect, quad: Quad) -> Self {
        Self { bounds, quad: Some(quad).filter(is_tilted) }
    }

    /// Degrees; 0 for a line handled as level.
    pub fn tilt(&self) -> f32 {
        self.quad.as_ref().map_or(0.0, tilt)
    }
}

impl From<Rect> for TiltedBox {
    fn from(bounds: Rect) -> Self {
        Self { bounds, quad: None }
    }
}

/// The slope of the top and bottom edges in degrees; positive when the line goes down to the right.
pub fn tilt(quad: &Quad) -> f32 {
    let x = (quad.ur.x - quad.ul.x) + (quad.lr.x - quad.ll.x);
    let y = (quad.ur.y - quad.ul.y) + (quad.lr.y - quad.ll.y);
    y.atan2(x).to_degrees()
}

fn is_tilted(quad: &Quad) -> bool {
    let distance = |a: Point, b: Point| (a.x - b.x).hypot(a.y - b.y);
    let angle = tilt(quad).abs();
    let rise = distance(quad.ul, quad.ur) * angle.to_radians().sin();
    (MIN_TILT..=MAX_TILT).contains(&angle) && rise >= MIN_RISE * distance(quad.ul, quad.ll)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quad of a line `width` long and 10 high that goes down by `degrees`.
    fn line(width: f32, degrees: f32) -> Quad {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let at = |x: f32, y: f32| Point::new(x * cos - y * sin, x * sin + y * cos);
        Quad::new(at(0.0, 0.0), at(width, 0.0), at(0.0, 10.0), at(width, 10.0))
    }

    #[test]
    fn only_a_slanted_line_keeps_its_corners() {
        let tilted = |width, degrees| TiltedBox::new(Rect::from(line(width, degrees)), line(width, degrees)).quad.is_some();
        assert!(tilted(100.0, 30.0));
        assert!(tilted(100.0, -30.0));
        assert!(!tilted(100.0, 1.0), "flat enough");
        assert!(!tilted(100.0, 85.0), "upright text");
        assert!(!tilted(20.0, 3.0), "a short word with uncertain corners");
        assert!((tilt(&line(100.0, 30.0)) - 30.0).abs() < 0.01);
    }
}
