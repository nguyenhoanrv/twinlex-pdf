//! The ink of a line of text: where it is, how dark each pixel is, and its colour.

use super::glyphs::INK;
use crate::ocr::{Bounds, Word};
use crate::picture::{Picture, Plane, Raster, median, median_color, percentile, shape};

/// Red, green, blue.
pub type Color = [u8; 3];

/// Whole pixels: left, top, right, bottom, the last two excluded.
pub type Pixels = [i64; 4];

pub struct Ink {
    /// From 0 (the ground) to 1 (the colour of the text), without empty edges.
    pub dark: Plane<f32>,
    pub bounds: Pixels,
    pub color: Color,
}

/// Less contrast than this is no text.
const MIN_CONTRAST: f64 = 18.0;

/// The colour of a picture at its channels' medians.
pub fn to_color(median: [f64; 3]) -> Color {
    [median[2] as u8, median[1] as u8, median[0] as u8]
}

pub fn rounded(bounds: &Bounds) -> Pixels {
    bounds.map(|v| v.round_ties_even() as i64)
}

/// The colour around a box, in a frame `pad` pixels wide.
pub fn around(image: &Picture, bounds: &Bounds, pad: i64) -> Option<Color> {
    let (w, h) = (image.width as i64, image.height as i64);
    let [x0, y0, x1, y1] = rounded(bounds);
    let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(w), y1.min(h));
    let sides = [(x0, y0 - pad, x1, y0), (x0, y1, x1, y1 + pad), (x0 - pad, y0, x0, y1), (x1, y0, x1 + pad, y1)];
    let pixels = sides.into_iter().flat_map(|(left, top, right, bottom)| {
        let (left, right) = (left.max(0), right.min(w));
        (top.max(0)..bottom.min(h)).flat_map(move |y| (left..right).map(move |x| image.at(x as usize, y as usize)))
    });
    median_color(pixels).map(to_color)
}

/// The ink of the line in `bounds` on a ground of the colour `ground`. Across, only the boxes of its words count, so that a sign beside the
/// line is no ink of it. `above` and `below`: where the boxes of the lines above and below end and start, when they reach into this one;
/// letters of theirs that reach in are left out.
pub fn measure(image: &Picture, bounds: &Bounds, ground: Color, words: &[Word], above: Option<f64>, below: Option<f64>) -> Option<Ink> {
    let (w, h) = (image.width as i64, image.height as i64);
    let [mut x0, y0, mut x1, y1] = *bounds;
    let mut pad = (0.12 * (y1 - y0)) as i64 + 2;
    if !words.is_empty() {
        x0 = words.iter().map(|word| word.bounds[0]).fold(f64::MAX, f64::min);
        x1 = words.iter().map(|word| word.bounds[2]).fold(f64::MIN, f64::max);
        pad = 2;
    }
    let (left, right) = ((x0 as i64 - pad).max(0), (x1 as i64 + pad + 1).min(w));
    let (top, bottom) = ((y0 as i64).max(0), (y1 as i64 + 1).min(h));
    if left >= right || top >= bottom {
        return None;
    }
    let ground = [f32::from(ground[2]), f32::from(ground[1]), f32::from(ground[0])];
    let crop = image.crop(left as usize, top as usize, right as usize, bottom as usize);
    let colors = || crop.data.as_chunks::<3>().0.iter().map(|p| [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]);
    let contrast: Vec<f32> = colors().map(|p| (0..3).map(|c| (p[c] - ground[c]).powi(2)).sum::<f32>().sqrt()).collect();
    let most = percentile(&mut contrast.clone(), 99.5);
    if most < MIN_CONTRAST {
        return None;
    }
    let text = || crop.data.as_chunks::<3>().0.iter().zip(&contrast).filter(|(_, c)| f64::from(**c) >= 0.75 * most);
    let color = median_color(text().map(|(p, _)| p.as_slice()))?;
    let way: [f32; 3] = std::array::from_fn(|c| color[c] as f32 - ground[c]);
    let length: f32 = way.iter().map(|v| v * v).sum();
    let dark = colors().map(|p| ((0..3).map(|c| (p[c] - ground[c]) * way[c]).sum::<f32>() / length).clamp(0.0, 1.0)).collect();
    let mut dark = Raster::from_data(crop.width, crop.height, 1, dark);
    let (above, below) = (above.map_or(0, |v| (v - top as f64) as i64), below.map_or(0, |v| (bottom as f64 - v) as i64));
    if above > 0 || below > 0 {
        drop_neighbours(&mut dark, above, below);
    }
    let (ix0, iy0, ix1, iy1) = super::glyphs::ink_bounds(&dark)?;
    let bounds = [left + ix0 as i64, top + iy0 as i64, left + ix1 as i64, top + iy1 as i64];
    Some(Ink { dark: dark.crop(ix0, iy0, ix1, iy1), bounds, color: to_color(color) })
}

/// Erases what reaches in from the line above within the first `above` rows, or from the one below within the last `below`: a band of ink at
/// the edge, which ends there, with a blank row between it and the line. A single band is the line itself.
fn drop_neighbours(dark: &mut Plane<f32>, above: i64, below: i64) {
    let rows: Vec<bool> = (0..dark.height).map(|y| dark.row(y).iter().any(|v| *v > INK)).collect();
    let mut bands = Vec::new();
    let mut start = 0;
    for part in rows.chunk_by(|a, b| a == b) {
        if part[0] {
            bands.push((start, start + part.len()));
        }
        start += part.len();
    }
    if bands.len() < 2 {
        return;
    }
    let width = dark.width;
    if above > 0 && bands[0].1 as i64 <= above {
        dark.data[..bands[0].1 * width].fill(0.0);
        bands.remove(0);
    }
    if below > 0 && bands.len() >= 2 && bands[bands.len() - 1].0 as i64 >= rows.len() as i64 - below {
        dark.data[bands[bands.len() - 1].0 * width..].fill(0.0);
    }
}

/// How wide the strokes are, in pixels: twice the middle distance from their spines to their edges, which is about a pixel too much.
pub fn stroke(dark: &Plane<f32>) -> f64 {
    let marks = dark.map(|v| v > 0.5);
    let distance = shape::distance(&marks);
    let highest = crate::picture::filter::dilate(&distance, 3);
    let spine = distance.data.iter().zip(&highest.data).filter(|(own, near)| **own > 0.9 && **own >= **near - 1e-6);
    2.0 * median(&mut spine.map(|(own, _)| f64::from(*own)).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_of_the_line_above_is_dropped() {
        let plane = |bands: &[(usize, usize)]| {
            let mut plane = Plane::<f32>::new(30, 40, 1);
            bands.iter().flat_map(|(from, to)| *from..*to).for_each(|y| plane.row_mut(y)[5..25].fill(1.0));
            plane
        };
        let mut dark = plane(&[(0, 5), (12, 36)]);
        drop_neighbours(&mut dark, 8, 0);
        assert_eq!(dark.data, plane(&[(12, 36)]).data);
        let mut only = plane(&[(0, 20)]);
        drop_neighbours(&mut only, 8, 0);
        assert_eq!(only.data, plane(&[(0, 20)]).data, "the line itself");
    }
}
