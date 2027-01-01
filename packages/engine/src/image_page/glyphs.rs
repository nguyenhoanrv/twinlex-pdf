//! Text drawn in one of the Noto fonts at a size in pixels, to compare it with the text of a picture.
//!
//! Drawn with FreeType's own settings and every letter on a whole pixel, as Pillow does: the sizes and strokes measured on pictures were
//! weighed against such letters.

use std::cell::RefCell;

use freetype::{Library, face::LoadFlag};

use crate::drawing::Face;
use crate::picture::{Plane, Raster};

/// The ink of a drawn text, without empty edges.
pub struct Drawn {
    /// From 0 to 1.
    pub ink: Plane<f32>,
    /// The row of the baseline.
    pub baseline: f64,
}

type Faces = Vec<(Face, freetype::Face<&'static [u8]>)>;

thread_local! {
    static LOADED: RefCell<Option<(Library, Faces)>> = const { RefCell::new(None) };
}

/// Darker than this is ink.
pub const INK: f32 = 0.4;

/// One letter: its dots, and where they start from the pen.
struct Letter {
    width: usize,
    dots: Vec<u8>,
    left: i32,
    top: i32,
}

/// FreeType counts in the C type `long`, which has 32 bits on Windows and 64 elsewhere.
fn wide(units: impl Into<i64>) -> i64 {
    units.into()
}

const fn pixels(units: i64) -> i32 {
    ((units + 32) >> 6) as i32
}

/// `None` when there is nearly nothing to see.
pub fn draw(text: &str, face: Face, size: f64) -> Result<Option<Drawn>, freetype::Error> {
    LOADED.with_borrow_mut(|loaded| {
        let (library, faces) = match loaded {
            Some(loaded) => loaded,
            None => loaded.insert((Library::init()?, Vec::new())),
        };
        let at = match faces.iter().position(|(known, _)| *known == face) {
            Some(at) => at,
            None => {
                faces.push((face, library.new_memory_face2(face.file(), 0)?));
                faces.len() - 1
            }
        };
        let font = &faces[at].1;
        let units = (size as f32 * 64.0) as isize;
        font.set_char_size(units, units, 0, 0)?;
        let (mut pen, mut letters) = (0i64, Vec::new());
        for c in text.chars() {
            font.load_glyph(font.get_char_index(c as usize).unwrap_or(0), LoadFlag::RENDER)?;
            let slot = font.glyph();
            let bitmap = slot.bitmap();
            let (width, pitch) = (bitmap.width() as usize, bitmap.pitch().unsigned_abs() as usize);
            let dots = bitmap.buffer().chunks(pitch.max(1)).flat_map(|row| &row[..width.min(row.len())]).copied().collect();
            letters.push(Letter { width, dots, left: pixels(pen) + slot.bitmap_left(), top: -slot.bitmap_top() });
            pen += wide(slot.metrics().horiAdvance);
        }
        Ok(compose(&letters))
    })
}

fn compose(letters: &[Letter]) -> Option<Drawn> {
    let seen = || letters.iter().filter(|letter| letter.width > 0 && !letter.dots.is_empty());
    let height = |letter: &Letter| (letter.dots.len() / letter.width) as i32;
    let (left, top) = (seen().map(|l| l.left).min()?, seen().map(|l| l.top).min()?);
    let (right, bottom) = (seen().map(|l| l.left + l.width as i32).max()?, seen().map(|l| l.top + height(l)).max()?);
    let mut all: Plane<u8> = Raster::new((right - left) as usize, (bottom - top) as usize, 1);
    for letter in seen() {
        for (y, row) in letter.dots.chunks(letter.width).enumerate() {
            let start = (letter.left - left) as usize;
            for (to, dot) in all.row_mut(y + (letter.top - top) as usize)[start..][..letter.width].iter_mut().zip(row) {
                if *dot > 0 {
                    let under = u32::from(*to) * u32::from(255 - *dot) + 128;
                    *to = (u32::from(*dot) + (((under >> 8) + under) >> 8)).min(255) as u8;
                }
            }
        }
    }
    let ink = all.map(|v| f32::from(v) / 255.0);
    let (x0, y0, x1, y1) = ink_bounds(&ink)?;
    Some(Drawn { ink: ink.crop(x0, y0, x1, y1), baseline: f64::from(-top) - y0 as f64 })
}

/// The box of the ink in a picture of it; `None` for a few dots only.
pub fn ink_bounds(ink: &Plane<f32>) -> Option<crate::picture::shape::Bounds> {
    let marks = ink.map(|v| u8::from(v > INK));
    (marks.data.iter().filter(|m| **m > 0).count() >= 4).then(|| crate::picture::shape::bounds(&marks)).flatten()
}
