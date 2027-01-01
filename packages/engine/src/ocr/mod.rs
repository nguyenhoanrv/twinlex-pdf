//! Reading the text of pictures: of scanned pages, of slides exported as pictures, and of figures.
//!
//! Two engines do it: PP-OCRv6 ([`rapid`]) everywhere, and Apple Vision (`vision`) on macOS for image pages and figures.

pub mod order;
pub mod rapid;
mod rapid_boxes;
mod rapid_text;
#[cfg(target_os = "macos")]
pub mod vision;
pub mod words;

use mupdf::{Point, Quad, Rect};

use crate::drawing::tilted_box::TiltedBox;

/// Left, top, right, bottom in pixels of the picture.
pub type Bounds = [f64; 4];

/// Top left, top right, bottom right, bottom left.
pub type Corners = [(f64, f64); 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub bounds: Bounds,
}

/// A line of text in a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// From 0 to 1.
    pub confidence: f64,
    pub bounds: Bounds,
    /// The corners of the text itself when it runs slantwise.
    pub corners: Option<Corners>,
    pub words: Vec<Word>,
}

/// What language the picture is read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Lines with Han, kana or Hangul are dropped: a model that knows many languages takes icons for Han characters.
    English,
    Japanese,
}

impl Reading {
    /// For a source language of [`crate::source_lang`].
    pub fn of(lang: &str) -> Self {
        if lang == crate::source_lang::JAPANESE { Self::Japanese } else { Self::English }
    }
}

/// The corners of a line, kept only when it is handled as slanted.
pub fn slanted(bounds: &Bounds, corners: &Corners) -> Option<Corners> {
    let rect = Rect::new(bounds[0] as f32, bounds[1] as f32, bounds[2] as f32, bounds[3] as f32);
    TiltedBox::new(rect, quad(corners)).quad.map(|_| *corners)
}

/// The slope of a line in degrees, positive when it goes down to the right.
pub fn tilt(corners: &Corners) -> f64 {
    f64::from(crate::drawing::tilted_box::tilt(&quad(corners)))
}

fn quad(corners: &Corners) -> Quad {
    let [ul, ur, lr, ll] = corners.map(|(x, y)| Point::new(x as f32, y as f32));
    Quad::new(ul, ur, ll, lr)
}

/// The upright box around some points.
pub fn around(points: &[(f64, f64)]) -> Bounds {
    points.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, (x, y)| [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_slopes_are_slanted_and_trembling_corners_are_not() {
        let slanted = |width: f64, height: f64, degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (across, down) = ((width * cos, width * sin), (-height * sin, height * cos));
            let corners = [(0.0, 0.0), across, (across.0 + down.0, across.1 + down.1), down];
            slanted(&around(&corners), &corners).is_some()
        };
        assert!([3.0, -5.0, 38.0, 70.0].into_iter().all(|degrees| slanted(400.0, 40.0, degrees)));
        assert!(!slanted(60.0, 40.0, 3.0), "a short word");
        assert!(!slanted(400.0, 40.0, 1.0) && !slanted(400.0, 40.0, 90.0), "level, and upright");
    }
}
