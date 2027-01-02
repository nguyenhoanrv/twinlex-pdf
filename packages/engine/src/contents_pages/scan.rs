//! Contents pages of scans: the text is ink in a picture, and its OCR knows where it is, but not how it looks.
//!
//! [`Scan::measure`] finds the size, the slant and the colour of the letters in the picture. [`Scan::paint`] covers the old text with a clean
//! piece of paper from the same row, so that the grain of the paper stays, and moves the ink of page numbers instead of typing them again:
//! an OCR often misreads digits. All boxes here are turned with the page, so that on a tilted scan the neighbouring lines stay whole.

use std::collections::BTreeMap;

use jpeg_encoder::{ColorType, Encoder};
use mupdf::pdf::{PdfDocument, PdfPage};
use mupdf::{Colorspace, Image, Pixmap, Point, Rect};
use twinlex_contracts::cjk::is_cjk;

use super::ContentsPage;
use super::cells::Cell;
use super::frame::Frame;
use crate::drawing::{Canvas, Faces};
use crate::picture::page::{draw_at, own_resolution, to_image};
use crate::picture::{Picture, Plane, draw, filter, inpaint::inpaint, median_color, percentile};

/// A pixel this far from the colour of the paper is ink.
const INK: f64 = 40.0;
/// How far ink goes above and below the baseline, and how much wider than its box a text may be (in em).
const ASCENT: f32 = 0.95;
const DESCENT: f32 = 0.40;
const BESIDE: f32 = 0.3;
/// The slants to try, as a part of the height.
const SLANTS: [f32; 5] = [0.0, 0.08, 0.16, 0.24, 0.32];
const ITALIC_SLANT: f32 = 0.15;
/// The right slant makes upright strokes at least this many times sharper.
const ITALIC_GAIN: f64 = 1.04;
/// Less ink, in pixels, says nothing.
const MIN_INK: usize = 20;
/// The size the ink has, as a part of the one the OCR gave. Beyond it the OCR misread the text.
const SIZE_RANGE: std::ops::RangeInclusive<f32> = 0.6..=1.7;
/// Pixels an inch the picture is worked on with.
const RESOLUTION: (f64, f64) = (150.0, 400.0);
/// The window that finds the paper under the text, and how much darker than it ink is.
const PAPER_WINDOW: usize = 41;
const DARKER: i16 = 35;
/// Clean paper is looked for in steps of this many pixels, and may have this part of ink.
const DONOR_STEP: usize = 12;
const CLEAN: f64 = 0.002;
const JPEG_QUALITY: u8 = 90;

/// A box of the page in pixels, and which of them lie in the turned box.
struct Window {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    inside: Plane<u8>,
}

/// What a cell looks like in the picture.
#[derive(Clone, Copy, Default)]
struct Look {
    size: Option<f32>,
    is_italic: Option<bool>,
    color: Option<[f32; 3]>,
}

/// The picture of a scanned page.
pub struct Scan {
    image: Picture,
    /// Pixels in a point.
    scale: f32,
    is_jpeg: bool,
}

fn is_jpeg(page: &PdfPage) -> Result<bool, mupdf::Error> {
    let Some(images) = page.resources()?.get_dict("XObject")? else { return Ok(false) };
    for n in 0..images.dict_len()? {
        let Some(filter) = images.get_dict_val(n as i32)?.map(|image| image.get_dict("Filter")).transpose()?.flatten() else { continue };
        if filter.to_string().contains("DCTDecode") {
            return Ok(true);
        }
    }
    Ok(false)
}

fn sum(pixel: &[u8]) -> f32 {
    f32::from(pixel[0]) + f32::from(pixel[1]) + f32::from(pixel[2])
}

/// The ink in a part of the picture, and nothing of what is beside the turned box.
fn ink(part: &Picture, inside: &Plane<u8>) -> Plane<bool> {
    let pixels = || part.data.as_chunks::<3>().0.iter().zip(&inside.data).filter(|(_, inside)| **inside > 0).map(|(pixel, _)| pixel);
    let bright = percentile(&mut pixels().map(|pixel| sum(pixel)).collect::<Vec<_>>(), 60.0);
    let paper = median_color(pixels().filter(|pixel| f64::from(sum(*pixel)) >= bright).map(|pixel| &pixel[..])).unwrap_or([255.0; 3]);
    let is_ink = |pixel: &[u8; 3]| pixel.iter().zip(paper).map(|(a, b)| (f64::from(*a) - b).powi(2)).sum::<f64>().sqrt() > INK;
    let marks = part.data.as_chunks::<3>().0.iter().zip(&inside.data).map(|(pixel, inside)| *inside > 0 && is_ink(pixel));
    Plane::from_data(part.width, part.height, 1, marks.collect())
}

/// The best slant of some ink, and how much sharper its upright strokes get with it.
fn slant_of(ink: &Plane<bool>) -> (f32, f64) {
    let sharpness = |slant: f32| {
        let mut columns = vec![0f32; ink.width + 2 * ink.height];
        for y in 0..ink.height {
            // the top goes to the left: text that leans to the right stands up
            let shift = slant * (y as f32 - 0.75 * ink.height as f32) + ink.height as f32;
            let (whole, part) = (shift.floor() as usize, shift.fract());
            for x in (0..ink.width).filter(|x| ink.row(y)[*x]) {
                columns[x + whole] += 1.0 - part;
                columns[x + whole + 1] += part;
            }
        }
        columns.iter().map(|count| f64::from(*count).powi(2)).sum::<f64>()
    };
    let scores = SLANTS.map(sharpness);
    let best = (0..SLANTS.len()).fold(0, |best, n| if scores[n] > scores[best] { n } else { best });
    (SLANTS[best], scores[best] / scores[0].max(1e-6))
}

/// The box of some marks, its ends excluded.
fn bounds(marks: &Plane<bool>) -> Option<(usize, usize, usize, usize)> {
    let has = |x: usize| (0..marks.height).any(|y| marks.row(y)[x]);
    let (left, right) = ((0..marks.width).find(|x| has(*x))?, (0..marks.width).rev().find(|x| has(*x))?);
    let rows = |y: &usize| marks.row(*y).contains(&true);
    Some((left, (0..marks.height).find(rows)?, right + 1, (0..marks.height).rev().find(rows)? + 1))
}

/// Where the ink of a page is, to find clean paper: for each row, how many pixels left of a place are ink.
struct InkMap(Plane<u32>);

impl InkMap {
    fn new(image: &Picture) -> Self {
        let gray: Vec<u8> = image.data.as_chunks::<3>().0.iter().map(|pixel| (sum(pixel) / 3.0) as u8).collect();
        let gray = Plane::from_data(image.width, image.height, 1, gray);
        let paper = filter::median(&gray, PAPER_WINDOW);
        let mut counts = Plane::new(image.width + 1, image.height, 1);
        for y in 0..image.height {
            let mut count = 0;
            for (to, (gray, paper)) in counts.row_mut(y)[1..].iter_mut().zip(gray.row(y).iter().zip(paper.row(y))) {
                count += u32::from(i16::from(*gray) < i16::from(*paper) - DARKER);
                *to = count;
            }
        }
        Self(counts)
    }

    /// The start of the nearest clean piece of paper in the same rows, as wide as the window.
    fn donor(&self, window: &Window) -> Option<usize> {
        let (image_width, width) = (self.0.width - 1, window.x1 - window.x0);
        let is_clean = |x: &usize| {
            let count: u32 = (window.y0..window.y1).map(|y| self.0.row(y)[x + width] - self.0.row(y)[*x]).sum();
            f64::from(count) < CLEAN * (width * (window.y1 - window.y0)) as f64
        };
        (1..image_width / DONOR_STEP).find_map(|step| {
            let right = Some(window.x0 + step * DONOR_STEP).filter(|x| x + width <= image_width);
            let left = window.x0.checked_sub(step * DONOR_STEP);
            right.filter(is_clean).or_else(|| left.filter(is_clean))
        })
    }
}

/// The middle colour of the pixels of `part` that are not in `mask`.
fn paper_of(part: &Picture, mask: Option<&Plane<u8>>) -> Option<[f64; 3]> {
    let pixels = part.data.as_chunks::<3>().0.iter().enumerate();
    median_color(pixels.filter(|(n, _)| mask.is_none_or(|mask| mask.data[*n] == 0)).map(|(_, pixel)| &pixel[..]))
}

impl Scan {
    pub fn read(page: &PdfPage) -> Result<Self, mupdf::Error> {
        let image = draw_at(page, own_resolution(page)?.clamp(RESOLUTION.0, RESOLUTION.1).floor())?;
        let scale = image.width as f32 / page.bounds()?.width();
        Ok(Self { image, scale, is_jpeg: is_jpeg(page)? })
    }

    /// The box of a cell by its baseline and font size: the boxes of an OCR are lower than the ink.
    fn window(&self, cell: &Cell, frame: &Frame) -> Option<Window> {
        let (left, right) = (cell.bounds.x0 - BESIDE * cell.size, cell.bounds.x1 + BESIDE * cell.size);
        let (top, bottom) = (cell.base - ASCENT * cell.size, cell.base + DESCENT * cell.size);
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(x, y)| {
            let at = frame.to_page(Point::new(x, y));
            (at.x * self.scale, at.y * self.scale)
        });
        let least = |values: [f32; 4]| values.into_iter().fold(f32::INFINITY, f32::min).max(0.0) as usize;
        let most = |values: [f32; 4], end: usize| (values.into_iter().fold(0.0, f32::max) as usize + 1).min(end);
        let (xs, ys) = (corners.map(|corner| corner.0), corners.map(|corner| corner.1));
        let (x0, y0, x1, y1) = (least(xs), least(ys), most(xs, self.image.width), most(ys, self.image.height));
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let mut inside = Plane::new(x1 - x0, y1 - y0, 1);
        let corner = |(x, y): (f32, f32)| ((x - x0 as f32).round_ties_even() as i64, (y - y0 as f32).round_ties_even() as i64);
        draw::fill_convex(&mut inside, &corners.map(corner), 1);
        Some(Window { x0, y0, x1, y1, inside })
    }

    fn part(&self, window: &Window) -> Picture {
        self.image.crop(window.x0, window.y0, window.x1, window.y1)
    }

    fn look(&self, cell: &Cell, frame: &Frame, faces: &Faces) -> Look {
        let Some(window) = self.window(cell, frame) else { return Look::default() };
        let part = self.part(&window);
        let ink = ink(&part, &window.inside);
        let Some((x0, y0, x1, y1)) = bounds(&ink) else { return Look::default() };
        let mut pixels: Vec<&[u8; 3]> = part.data.as_chunks::<3>().0.iter().zip(&ink.data).filter(|(_, ink)| **ink).map(|(pixel, _)| pixel).collect();
        if pixels.len() < MIN_INK {
            return Look::default();
        }
        pixels.sort_by(|a, b| sum(*a).total_cmp(&sum(*b)));
        let darkest = &pixels[..(pixels.len() / 5).max(8)];
        let mean = |channel: usize| darkest.iter().map(|pixel| f32::from(pixel[channel])).sum::<f32>() / darkest.len() as f32 / 255.0;

        let text = cell.text.trim();
        // these fonts have no Japanese letters, which are as wide as they are high
        let natural: f32 = text.chars().map(|c| if is_cjk(c) { 1.0 } else { faces.width(cell.style.face, c.encode_utf8(&mut [0; 4]), 1.0) }).sum();
        let size = (natural > 0.0 && text.chars().count() >= 3).then(|| (x1 - x0) as f32 / self.scale / natural);
        let is_italic = (y1 - y0 >= 6 && x1 - x0 >= 12).then(|| {
            let (slant, gain) = slant_of(&ink.crop(x0, y0, x1, y1));
            slant >= ITALIC_SLANT && gain >= ITALIC_GAIN
        });
        // the picture has blue first
        Look { size: size.filter(|size| SIZE_RANGE.contains(&(size / cell.size))), is_italic, color: Some([mean(2), mean(1), mean(0)]) }
    }

    /// Gives the cells of `page` the size, the slant and the colour of their ink. Titles that start at the same place look alike, and their
    /// page numbers are as large.
    pub fn measure(&self, page: &mut ContentsPage, faces: &Faces) {
        let frame = page.frame;
        let mut levels: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        for (n, entry) in page.entries.iter().enumerate() {
            levels.entry((entry.lines[0].bounds.x0 / 4.0).round_ties_even() as i64).or_default().push(n);
        }
        for level in levels.values() {
            let looks: Vec<Vec<Look>> =
                level.iter().map(|n| page.entries[*n].lines.iter().map(|line| self.look(line, &frame, faces)).collect()).collect();
            let all = || looks.iter().flatten();
            let sizes: Vec<f32> = all().filter_map(|look| look.size).collect();
            let known = || level.iter().flat_map(|n| &page.entries[*n].lines).map(|line| line.size).collect();
            let size = super::median(if sizes.len() >= 2 { sizes } else { known() }).unwrap_or_default();
            let votes: Vec<bool> = all().filter_map(|look| look.is_italic).collect();
            let is_italic = (votes.len() >= 3).then(|| votes.iter().filter(|vote| **vote).count() * 2 > votes.len());
            for (n, looks) in level.iter().zip(&looks) {
                let entry = &mut page.entries[*n];
                for (line, look) in entry.lines.iter_mut().zip(looks) {
                    line.size = size;
                    line.style.is_italic = is_italic.or(look.is_italic).unwrap_or(line.style.is_italic);
                    line.style.color = look.color.unwrap_or(line.style.color);
                }
                entry.page.size = size;
                entry.page.style.color = self.look(&entry.page, &frame, faces).color.unwrap_or(entry.page.style.color);
            }
        }
        for heading in &mut page.headings {
            let (look, line) = (self.look(&heading.line, &frame, faces), &mut heading.line);
            line.size = look.size.unwrap_or(line.size);
            line.style.is_italic = look.is_italic.unwrap_or(line.style.is_italic);
            line.style.color = look.color.unwrap_or(line.style.color);
        }
    }

    /// Takes the ink in `window` out of `cleaned`, which is the picture without the text that is gone already.
    fn clean(&self, cleaned: &mut Picture, window: &Window, paper: &InkMap) {
        let part = self.part(window);
        let mut mask = filter::dilate(&ink(&part, &window.inside).map(u8::from), 5);
        mask.data.iter_mut().zip(&window.inside.data).for_each(|(mask, inside)| *mask &= inside);
        let mut out = cleaned.crop(window.x0, window.y0, window.x1, window.y1);
        match paper.donor(window) {
            None => inpaint(&mut out, &mask),
            Some(x) => {
                let donor = self.image.crop(x, window.y0, x + part.width, window.y1);
                let shift = match (paper_of(&part, Some(&mask)), paper_of(&donor, None)) {
                    (Some(here), Some(there)) => std::array::from_fn(|channel| (here[channel] - there[channel]) as f32),
                    _ => [0.0; 3],
                };
                let share = filter::blur_plane(&mask.map(f32::from), 1.5); // soft edges
                let pixels = out.data.as_chunks_mut::<3>().0.iter_mut().zip(donor.data.as_chunks::<3>().0);
                for ((to, from), share) in pixels.zip(&share.data) {
                    for channel in 0..3 {
                        let new = (f32::from(from[channel]) + shift[channel]).clamp(0.0, 255.0);
                        to[channel] = (f32::from(to[channel]) * (1.0 - share) + new * share).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        cleaned.paste(&out, window.x0, window.y0);
    }

    /// A picture that covers a part of the page, as JPEG where the page is one.
    fn cover(&self, part: &Picture) -> anyhow::Result<Image> {
        let (Ok(width), Ok(height), true) = (u16::try_from(part.width), u16::try_from(part.height), self.is_jpeg) else {
            return Ok(to_image(part)?);
        };
        let mut file = Vec::new();
        Encoder::new(&mut file, JPEG_QUALITY).encode(&part.data, width, height, ColorType::Bgr)?;
        Ok(Image::from_bytes(&file)?)
    }

    fn place(&self, window: &Window) -> Rect {
        let [x0, y0, x1, y1] = [window.x0, window.y0, window.x1, window.y1].map(|v| v as f32 / self.scale);
        Rect::new(x0, y0, x1, y1)
    }

    /// Covers the cells `erased`, and draws the ink of those in `moved` where they start and stand now, in the coordinates of `frame`.
    pub fn paint(
        &self,
        document: &mut PdfDocument,
        index: i32,
        frame: &Frame,
        erased: &[&Cell],
        moved: &[(&Cell, Point)],
        faces: &Faces,
    ) -> anyhow::Result<()> {
        if erased.is_empty() {
            return Ok(());
        }
        let paper = InkMap::new(&self.image);
        let windows: Vec<Window> = erased.iter().filter_map(|cell| self.window(cell, frame)).collect();
        let mut cleaned = self.image.clone();
        windows.iter().for_each(|window| self.clean(&mut cleaned, window, &paper));
        let mut page = document.load_pdf_page(index)?;
        let mut canvas = Canvas::new(document, &mut page, faces)?;
        for window in &windows {
            canvas.image(&self.cover(&cleaned.crop(window.x0, window.y0, window.x1, window.y1))?, &self.place(window))?;
        }
        for (cell, to) in moved {
            let Some(window) = self.window(cell, frame) else { continue };
            let part = self.part(&window);
            let share = filter::blur_plane(&filter::dilate(&ink(&part, &window.inside).map(|ink| f32::from(u8::from(ink))), 3), 0.8);
            let (from, to) = (frame.to_page(Point::new(cell.bounds.x0, cell.base)), frame.to_page(*to));
            let (place, dx, dy) = (self.place(&window), to.x - from.x, to.y - from.y);
            let place = Rect::new(place.x0 + dx, place.y0 + dy, place.x1 + dx, place.y1 + dy);
            canvas.image_with_mask(&to_image(&part)?, Some(&mask_of(&share)?), &place)?;
        }
        canvas.commit()?;
        Ok(())
    }
}

/// A gray picture, white where `share` is 1.
fn mask_of(share: &Plane<f32>) -> Result<Image, mupdf::Error> {
    let mut pixmap = Pixmap::new_with_w_h(&Colorspace::device_gray(), share.width as i32, share.height as i32, false)?;
    let stride = pixmap.stride() as usize;
    for (y, row) in pixmap.samples_mut().chunks_mut(stride).enumerate().take(share.height) {
        row.iter_mut().zip(share.row(y)).for_each(|(to, share)| *to = (share * 255.0).clamp(0.0, 255.0) as u8);
    }
    Image::from_pixmap(&pixmap)
}
