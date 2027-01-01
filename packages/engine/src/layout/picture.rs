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
    let places = |from: usize, to: usize| -> Vec<(usize, usize, f64)> {
        let place = |i| {
            let at = ((i as f64 + 0.5) * (from as f64 / to as f64) - 0.5).clamp(0.0, from as f64 - 1.0);
            (at as usize, (at as usize + 1).min(from - 1), at.fract())
        };
        (0..to).map(place).collect()
    };
    let mix = |a: u8, b: u8, part: f64| (f64::from(a) + (f64::from(b) - f64::from(a)) * part + 0.5).floor() as u8;
    let (columns, rows) = (places(width, to_width), places(height, to_height));
    let line = |y: usize| -> Vec<u8> {
        let row = &source[y * width * 3..][..width * 3];
        columns.iter().flat_map(|&(a, b, part)| (0..3).map(move |c| mix(row[a * 3 + c], row[b * 3 + c], part))).collect()
    };
    let wide: Vec<Vec<u8>> = (0..height).map(line).collect();
    rows.iter().flat_map(|&(a, b, part)| wide[a].iter().zip(&wide[b]).map(move |(&upper, &lower)| mix(upper, lower, part))).collect()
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
