//! The picture of a page that the layout model looks at.
//!
//! The model is sensitive to single pixels, and its boxes decide the paragraphs: each step gives what BabelDOC's Python code gives, which
//! uses MuPDF and OpenCV.

use mupdf::pdf::PdfDocument;
use mupdf::{Colorspace, Error, Matrix};

/// Width and height of the model's input.
pub const SIDE: usize = 1024;

pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Size of the page in points.
    pub page: [f32; 2],
    pub rgb: Vec<u8>,
}

/// The page without its rotation, a pixel for a point; a page more than twice as long as the model's input gets fewer.
pub fn render(document: &PdfDocument, page: u32) -> Result<Picture, Error> {
    let mut page = document.load_pdf_page(page as i32)?;
    let rotation = page.rotation()?;
    if rotation != 0 {
        page.set_rotation(0)?;
    }
    let bounds = page.bounds()?;
    let size = [bounds.x1 - bounds.x0, bounds.y1 - bounds.y0];
    let (longest, side) = (size[0].max(size[1]), SIDE as f32);
    let scale = if longest > 2.0 * side { (side * 72.0 / longest).floor().max(1.0) / 72.0 } else { 1.0 };
    let image = page.to_pixmap(&Matrix::new_scale(scale, scale), &Colorspace::device_rgb(), false, true);
    if rotation != 0 {
        page.set_rotation(rotation)?;
    }
    let image = image?;
    let (width, height, stride) = (image.width() as usize, image.height() as usize, image.stride() as usize);
    let rgb = image.samples().chunks(stride).take(height).flat_map(|row| &row[..width * 3]).copied().collect();
    Ok(Picture { width, height, page: size, rgb })
}

/// How the picture lies in the model's input.
pub struct Fit {
    pub scale: f64,
    pub left: f64,
    pub top: f64,
}

impl Picture {
    /// The picture scaled into a square with gray edges: all blue values, all green, all red.
    pub fn model_input(&self) -> (Vec<f32>, Fit) {
        let (width, height, side) = (self.width as f64, self.height as f64, SIDE as f64);
        let scale = (side / height).min(side / width);
        let (to_width, to_height) = ((width * scale).round_ties_even() as usize, (height * scale).round_ties_even() as usize);
        let small = resize(&self.rgb, self.width, self.height, to_width, to_height);
        let (left, top) = ((SIDE - to_width) / 2, (SIDE - to_height) / 2);
        let mut input = vec![114.0f32 / 255.0; 3 * SIDE * SIDE];
        for (y, row) in small.chunks(to_width * 3).enumerate() {
            for (x, pixel) in row.chunks(3).enumerate() {
                for channel in 0..3 {
                    input[channel * SIDE * SIDE + (top + y) * SIDE + left + x] = f32::from(pixel[2 - channel]) / 255.0;
                }
            }
        }
        let edge = |filled: f64| ((side - filled) / 2.0 - 0.1).round_ties_even();
        (input, Fit { scale, left: edge(width * scale), top: edge(height * scale) })
    }
}

/// OpenCV's bilinear `resize` of a picture with three bytes a pixel.
pub(crate) fn resize(source: &[u8], width: usize, height: usize, to_width: usize, to_height: usize) -> Vec<u8> {
    let resize = if cfg!(target_arch = "aarch64") { resize_arm } else { resize_fixed_point };
    resize(source, [width, height], [to_width, to_height])
}

/// OpenCV for ARM goes through KleidiCV, which rounds to bytes after the horizontal pass and again after the vertical one.
fn resize_arm(source: &[u8], [width, height]: [usize; 2], [to_width, to_height]: [usize; 2]) -> Vec<u8> {
    if width < 6 || to_width < 3 || to_width * 3 < width {
        return resize_fixed_point(source, [width, height], [to_width, to_height]); // KleidiCV leaves these to OpenCV
    }
    if (width, height) == (2 * to_width, 2 * to_height) {
        let at = |x: usize, y: usize, c: usize| u16::from(source[(y * width + x) * 3 + c]);
        let mean = |x, y, c| ((at(x, y, c) + at(x + 1, y, c) + at(x, y + 1, c) + at(x + 1, y + 1, c) + 2) >> 2) as u8;
        return (0..to_width * to_height * 3).map(|i| mean(i / 3 % to_width * 2, i / 3 / to_width * 2, i % 3)).collect();
    }
    // a place in the source has 16 bits after the point, of which 15 count as the weight of the next pixel
    let place = |at: i64, from: usize| {
        let pixel = |at: i64| at.clamp(0, from as i64 - 1) as usize;
        (pixel(at >> 16), pixel((at >> 16) + 1), ((at & 0xffff) >> 1) as i32)
    };
    let mix = |a: u8, b: u8, part: i32| (i32::from(a) + (((i32::from(b) - i32::from(a)) * part + (1 << 14)) >> 15)) as u8;
    let columns: Vec<_> = arm_columns(width, to_width).into_iter().map(|at| place(at, width)).collect();
    let line = |y: usize| -> Vec<u8> {
        let row = &source[y * width * 3..][..width * 3];
        columns.iter().enumerate().map(|(i, &(a, b, part))| mix(row[a * 3 + i % 3], row[b * 3 + i % 3], part)).collect()
    };
    let wide: Vec<Vec<u8>> = (0..height).map(line).collect();
    let rows = (0..to_height).map(|y| place(arm_place(y, height, to_height), height));
    rows.flat_map(|(a, b, part)| wide[a].iter().zip(&wide[b]).map(move |(&upper, &lower)| mix(upper, lower, part))).collect()
}

fn rounded(value: u64, by: usize) -> i64 {
    ((value + by as u64 / 2) / by as u64) as i64
}

/// Where the middle of a scaled pixel lies in the source, 16 bits after the point, and half a step of the weight more.
fn arm_place(at: usize, from: usize, to: usize) -> i64 {
    rounded((((at as u64) << 16) + (1 << 15)) * from as u64, to) - (1 << 15) + 1
}

/// [`arm_place`] for each byte of a row, with the small errors that KleidiCV makes: it goes along the row in steps of 48 bytes, and by 8 in the
/// rest, and rounds the start of a step and the way from there separately. They move a byte in 20,000 by one, which can move a box of the
/// model by a fiftieth of a point, and a full stop at the edge of a box out of its paragraph.
fn arm_columns(from: usize, to: usize) -> Vec<i64> {
    let way = |pixels: usize| rounded((pixels as u64 * from as u64) << 16, to);
    let bytes = to * 3;
    let vectors = match () {
        () if to * 2 > from * 3 => 1,
        () if (from as f64 / to as f64) < 1.8 => 2,
        () => 3,
    };
    let in_steps = if from * 3 >= 16 * vectors { bytes / 32 * 32 } else { 0 };
    let start = rounded((from as u64) << 31, to) - (1 << 31) + (3 << 15);
    let step = rounded((from as u64 * 16) << 32, to);
    let mut places: Vec<i64> = (0..in_steps).map(|i| ((start + (i / 48) as i64 * step) >> 16) + way(i % 48 / 3)).collect();
    places.resize(bytes, 0);
    for first in (in_steps..bytes).step_by(8).map(|first| first.min(bytes - 8)) {
        for (i, place) in places.iter_mut().enumerate().skip(first).take(8) {
            *place = arm_place(first / 3, from, to) + (i / 3 - first / 3) as i64 * way(1);
        }
    }
    places
}

/// OpenCV's own arithmetic, with weights of 11 bits.
fn resize_fixed_point(source: &[u8], [width, height]: [usize; 2], [to_width, to_height]: [usize; 2]) -> Vec<u8> {
    let places = |from: usize, to: usize| -> Vec<(usize, usize, i32, i32)> {
        let place = |i| {
            let at = ((i as f64 + 0.5) * (from as f64 / to as f64) - 0.5) as f32;
            let (mut first, mut part) = (at.floor() as i64, at - at.floor());
            if first < 0 {
                (first, part) = (0, 0.0);
            }
            if first >= from as i64 - 1 {
                (first, part) = (from as i64 - 1, 0.0);
            }
            let weight = |share: f32| (share * 2048.0).round_ties_even() as i32;
            (first as usize, (first as usize + 1).min(from - 1), weight(1.0 - part), weight(part))
        };
        (0..to).map(place).collect()
    };
    let (columns, rows) = (places(width, to_width), places(height, to_height));
    let line = |y: usize| -> Vec<i32> {
        let row = &source[y * width * 3..][..width * 3];
        let mix = |a: u8, b: u8, of_a, of_b| i32::from(a) * of_a + i32::from(b) * of_b;
        columns.iter().flat_map(|&(a, b, of_a, of_b)| (0..3).map(move |c| mix(row[a * 3 + c], row[b * 3 + c], of_a, of_b))).collect()
    };
    let mut out = Vec::with_capacity(to_width * to_height * 3);
    let mut kept: Vec<(usize, Vec<i32>)> = Vec::new();
    for &(a, b, of_a, of_b) in &rows {
        kept.retain(|(y, _)| *y == a || *y == b);
        for y in [a, b] {
            if !kept.iter().any(|(known, _)| *known == y) {
                kept.push((y, line(y)));
            }
        }
        let of = |y: usize| &kept.iter().find(|(known, _)| *known == y).expect("just added").1;
        let mix = |(&upper, &lower): (&i32, &i32)| ((((of_a * (upper >> 4)) >> 16) + ((of_b * (lower >> 4)) >> 16) + 2) >> 2).clamp(0, 255);
        out.extend(of(a).iter().zip(of(b)).map(|pair| mix(pair) as u8));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_colours_when_it_is_scaled() {
        let source: Vec<u8> = (0..6 * 4).flat_map(|i| [i * 10, 7, 255 - i]).collect();
        for resize in [resize_arm, resize_fixed_point] {
            assert_eq!(resize(&source, [6, 4], [6, 4]), source, "the same size");
            let double = resize(&source, [6, 4], [12, 8]);
            assert_eq!(double.len(), 12 * 8 * 3);
            assert!(double.chunks(3).all(|pixel| pixel[1] == 7));
            assert_eq!(&double[..6], [0, 7, 255, 3, 7, 255], "a quarter of the way to the next pixel");
        }
    }

    /// The sums are those of `cv2.resize` of OpenCV 5.1.0 on a Mac with Apple silicon; it leaves the last size to its own arithmetic.
    #[test]
    fn the_scaled_picture_is_opencvs_to_the_last_bit() {
        let cases = [
            ([612, 792], [791, 1024], 10128769368796),
            ([595, 842], [724, 1024], 9276103894628),
            ([40, 60], [683, 1024], 8758502758322),
            ([1300, 2000], [666, 1024], 8497800379216),
            ([200, 100], [100, 50], 14380802453),
            ([320, 200], [100, 63], 22763440396),
        ];
        for (size, to, sum) in cases {
            let source: Vec<u8> = (0..(size[0] * size[1] * 3) as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
            let found: u64 = resize_arm(&source, size, to).iter().enumerate().map(|(i, &value)| u64::from(value) * (i as u64 % 65521 + 1)).sum();
            assert_eq!(found, sum, "{size:?} to {to:?}");
        }
    }

    #[test]
    fn the_input_is_centred_in_gray() {
        let picture = Picture { width: 2, height: 4, page: [2.0, 4.0], rgb: [255, 0, 51].repeat(8) };
        let (input, fit) = picture.model_input();
        assert_eq!((fit.scale, fit.left, fit.top), (256.0, 256.0, 0.0));
        let at = |channel: usize, x: usize, y: usize| input[channel * SIDE * SIDE + y * SIDE + x];
        assert_eq!([at(0, 300, 5), at(1, 300, 5), at(2, 300, 5)], [0.2, 0.0, 1.0], "blue, green, red");
        assert_eq!(at(0, 10, 5), 114.0 / 255.0);
    }
}
