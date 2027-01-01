//! Text that runs slantwise in figures and image pages (a label along an arrow, a stamp). Each line is turned level, measured like level
//! text, painted over along its own outline and written again at its angle.

use mupdf::Point;

use super::figures::with_plain_punctuation;
use super::layout::{self, Block, Layout};
use super::place::{ASCENT, DESCENT, MIN_SCALE, SCALE_STEP, STRONG, bgr, width, words};
use super::render::{self, Drawn, Outputs, Rendering, change, margin, parts};
use crate::drawing::tilted_box::MIN_TILT;
use crate::drawing::{Faces, Run};
use crate::ocr::{Corners, Line, Word, tilt};
use crate::picture::page::PagePicture;
use crate::picture::{Picture, Plane, draw, inpaint::inpaint, median, median_color, shape, warp};

/// Degrees. When the lines slope less than this, the scan is crooked; when more, they really run slantwise.
const MAX_SKEW: f64 = 8.0;

/// A slanted line.
pub struct Label {
    /// Measured in the levelled picture, but for its place, which is the upright box on the page.
    pub block: Block,
    angle: f64,
    /// From the levelled picture to that of the page.
    to_page: warp::Affine,
    level: Picture,
    /// Lines the label runs along, in the picture of the page: they stay.
    strokes: Plane<u8>,
    is_flat: bool,
}

/// The texts of a page or figure.
pub struct Texts {
    /// The lines that run with the page.
    pub layout: Layout,
    pub labels: Vec<Label>,
}

impl Texts {
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.layout.blocks.iter().chain(self.labels.iter().map(|label| &label.block))
    }

    pub fn blocks_mut(&mut self) -> impl Iterator<Item = &mut Block> {
        self.layout.blocks.iter_mut().chain(self.labels.iter_mut().map(|label| &mut label.block))
    }
}

/// Finds the texts of a picture that has been read. A crooked scan tilts all its lines alike; only those that slope in another way than the
/// page are slanted.
pub fn texts(page: &PagePicture, lines: &[Line]) -> Result<Texts, freetype::Error> {
    let angles: Vec<f64> = lines.iter().map(|line| line.corners.as_ref().map_or(0.0, tilt)).collect();
    let skew = median(&mut angles.clone());
    let skew = if skew.abs() < MAX_SKEW { skew } else { 0.0 };
    let is_slanted = |(line, angle): &(&Line, &f64)| line.corners.is_some() && (**angle - skew).abs() >= f64::from(MIN_TILT);
    let (slanted, level): (Vec<_>, Vec<_>) = lines.iter().zip(&angles).partition(is_slanted);
    let layout = layout::analyze(page, &level.into_iter().map(|(line, _)| line.clone()).collect::<Vec<_>>())?;
    let mut labels = Vec::new();
    for (n, (line, _)) in slanted.into_iter().enumerate() {
        if let Some(corners) = &line.corners {
            labels.extend(label(page, line, corners, layout.blocks.len() + n)?);
        }
    }
    Ok(Texts { layout, labels })
}

/// The level strokes that are longer than the label itself, as no letter is: the arrow it runs along.
fn strokes(level: &Picture, width: f64, height: f64, ground: [u8; 3]) -> Plane<u8> {
    let marks = level.data.as_chunks::<3>().0.iter().map(|p| p.iter().zip(ground).any(|(a, b)| a.abs_diff(b) > STRONG)).collect();
    let marks = Plane::from_data(level.width, level.height, 1, marks);
    let mut mask = Plane::new(level.width, level.height, 1);
    for (a, b) in draw::long_strokes(&marks, 360, width as i32, (width + height) as i64, 3) {
        if (b.1 - a.1).abs() as f64 <= 0.1 * (b.0 - a.0).abs() as f64 {
            draw::thick_line(&mut mask, a, b, 5, 255);
        }
    }
    mask
}

/// Measures a slanted line. `None` when there is nothing to translate in it.
fn label(page: &PagePicture, line: &Line, corners: &Corners, id: usize) -> Result<Option<Label>, freetype::Error> {
    let [ul, ur, lr, ll] = *corners;
    let length = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let center = (corners.iter().map(|p| p.0).sum::<f64>() / 4.0, corners.iter().map(|p| p.1).sum::<f64>() / 4.0);
    let (w, h) = ((length(ur, ul) + length(lr, ll)) / 2.0, (length(ll, ul) + length(lr, ur)) / 2.0);
    let (width, height) = ((w * 2.0 + 4.0 * h) as usize, (5.0 * h) as usize);
    let angle = tilt(corners);
    let mut matrix = warp::rotation(center, angle);
    matrix[2] += width as f64 / 2.0 - center.0;
    matrix[5] += height as f64 / 2.0 - center.1;
    let mut level = warp::affine(&page.image, &matrix, width, height);
    let usual = |image: &Picture| median_color(image.data.as_chunks::<3>().0.iter().map(|p| p.as_slice())).map_or([255; 3], |color| color.map(|v| v as u8));
    let strokes = strokes(&level, w, h, usual(&level));
    let ground = usual(&level);
    for (pixel, stroke) in level.data.as_chunks_mut::<3>().0.iter_mut().zip(&strokes.data) {
        if *stroke > 0 {
            *pixel = ground;
        }
    }
    let (width, height) = (width as f64, height as f64);
    let bounds = [(width - w) / 2.0, (height - h) / 2.0, (width + w) / 2.0, (height + h) / 2.0];
    let picture = PagePicture { image: level, page: page.page, origin: (0.0, 0.0), pixel: page.pixel };
    let word = Word { text: line.text.clone(), bounds };
    let line_there = Line { text: line.text.clone(), confidence: line.confidence, bounds, corners: None, words: vec![word] };
    let layout = layout::analyze(&picture, &[line_there])?;
    let Some(block) = layout.blocks.into_iter().find(|block| block.translate && !block.ink.is_empty()) else { return Ok(None) };
    let is_flat = block.area.is_some_and(|area| layout.areas[area].flat.is_some());
    let to_page = warp::inverse(&matrix);
    Ok(Some(Label {
        block: Block { id, place: page.to_points(line.bounds), ..block },
        angle,
        strokes: warp::affine_mask(&strokes, &to_page, page.image.width, page.image.height),
        to_page,
        level: picture.image,
        is_flat,
    }))
}

/// Paints over the labels with a new text. The patches are cut out at the end, so that those that overlap agree.
fn erase(image: &mut Picture, labels: &[(&Label, &str)]) -> Vec<[usize; 4]> {
    let mut boxes = Vec::new();
    for (label, _) in labels {
        let pad = margin(&label.block);
        let mut mask = Plane::<u8>::new(image.width, image.height, 1);
        for [x0, y0, x1, y1] in &label.block.ink {
            let corners = [(x0 - pad, y0 - pad), (x1 + pad, y0 - pad), (x1 + pad, y1 + pad), (x0 - pad, y1 + pad)].map(|(x, y)| {
                let (x, y) = warp::apply(&label.to_page, (x as f64, y as f64));
                (x.round_ties_even() as i64, y.round_ties_even() as i64)
            });
            draw::fill_convex(&mut mask, &corners, 255);
        }
        mask.data.iter_mut().zip(&label.strokes.data).filter(|(_, stroke)| **stroke > 0).for_each(|(mask, _)| *mask = 0);
        let Some((x0, y0, x1, y1)) = shape::bounds(&mask) else { continue };
        if label.is_flat {
            let ground = bgr(label.block.style.ground);
            image.data.as_chunks_mut::<3>().0.iter_mut().zip(&mask.data).filter(|(_, mask)| **mask > 0).for_each(|(pixel, _)| *pixel = ground);
        } else {
            inpaint(image, &mask);
        }
        boxes.push([x0, y0, x1, y1]);
    }
    boxes
}

/// The widest text around the middle of the old one that reaches no drawing beside it.
fn room(label: &Label) -> f64 {
    let (block, level) = (&label.block, &label.level);
    let [x0, _, x1, _] = block.ink[0];
    let (size, pad) = (block.style.size, margin(block));
    let top = (block.baseline - ASCENT * size).max(0.0) as usize;
    let bottom = (((block.baseline + DESCENT * size) as i64 + 1).max(0) as usize).min(level.height);
    let ground = bgr(block.style.ground);
    let is_busy = |x: i64| (top..bottom).any(|y| level.at(x as usize, y).iter().zip(ground).any(|(a, b)| a.abs_diff(b) > STRONG));
    let width = level.width as i64;
    let left = (0..(x0 - pad).clamp(0, width)).rev().find(|x| is_busy(*x)).map_or(0, |x| x + 1);
    let right = ((x1 + pad).clamp(0, width)..width).find(|x| is_busy(*x)).unwrap_or(width);
    let center = (x0 + x1) as f64 / 2.0;
    ((x1 - x0) as f64).max(2.0 * (center - left as f64).min(right as f64 - center) - 2.0 * pad as f64)
}

/// Writes each label on one line at its angle.
fn write(out: &mut Rendering, index: usize, page: &PagePicture, labels: &[(&Label, &str)], faces: &Faces) {
    for (label, text) in labels {
        let block = &label.block;
        let face = block.style.face;
        let text = words(text, face.is_bold).into_iter().map(|(word, _)| word).collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        let room = room(label);
        let fits = (room / width(faces, &text, face, block.style.size).max(1.0)).clamp(MIN_SCALE, 1.0);
        let scale = (1.0 - SCALE_STEP * ((1.0 - fits) / SCALE_STEP - 1e-9).ceil()).max(MIN_SCALE);
        let size = block.style.size * scale;
        let length = width(faces, &text, face, size);
        if length > room + 1.0 {
            out.warn(index, block.id, "overflow", &text);
        }
        let [x0, _, x1, _] = block.ink[0];
        let (x, y) = warp::apply(&label.to_page, ((x0 + x1) as f64 / 2.0 - length / 2.0, block.baseline));
        let at = Point::new((page.origin.0 + x * page.pixel.0) as f32, (page.origin.1 + y * page.pixel.1) as f32);
        let angle = label.angle.to_radians() as f32;
        out.runs.push(Run { angle, ..Run::new(text.clone(), at, (size * page.pixel.1) as f32, face, parts(block.style.color)) });
        let bounds = block.bounds.map(|v| v as f64);
        out.drawn.push(Drawn { block: block.id, bounds, scale, text });
    }
}

/// The translations as they are drawn, and the blocks that keep their old text because no font has every character of the new one: an empty
/// box would hide what stood there.
fn drawable<'a>(texts: &'a Texts, outputs: &Outputs, faces: &Faces) -> (Outputs, Vec<&'a Block>) {
    let plain = |block: &Block| Some((block.id, with_plain_punctuation(outputs.get(&block.id)?)));
    let mut drawable: Outputs = texts.blocks().filter_map(plain).collect();
    let is_refused = |block: &&Block| change(block, &drawable).is_some_and(|text| !faces.can_show(block.style.face, text));
    let refused: Vec<&Block> = texts.blocks().filter(is_refused).collect();
    refused.iter().for_each(|block| drop(drawable.remove(&block.id)));
    (drawable, refused)
}

/// Draws the translations of a whole page or figure on page `index` (from 0): its level blocks, and its slanted labels.
pub fn render(index: usize, page: &PagePicture, texts: &Texts, outputs: &Outputs, faces: &Faces) -> Rendering {
    let (drawable, refused) = drawable(texts, outputs, faces);
    let mut out = draw_all(index, page, texts, &drawable, faces);
    for block in refused {
        out.warn(index, block.id, "missing_character", outputs.get(&block.id).map_or("", String::as_str));
        out.refused.push(block.id);
    }
    out
}

fn draw_all(index: usize, page: &PagePicture, texts: &Texts, outputs: &Outputs, faces: &Faces) -> Rendering {
    let labels: Vec<(&Label, &str)> = texts.labels.iter().filter_map(|label| Some((label, change(&label.block, outputs)?))).collect();
    if labels.is_empty() {
        return render::render(index, page, &texts.layout, outputs, faces);
    }
    // the level texts are painted over in the picture without the labels, or their patches would bring parts of these back
    let mut erased = page.clone();
    let boxes = erase(&mut erased.image, &labels);
    let mut patches: Vec<_> =
        boxes.into_iter().map(|b| (page.to_points(b.map(|v| v as f64)), erased.image.crop(b[0], b[1], b[2], b[3]))).collect();
    let mut out = render::render(index, &erased, &texts.layout, outputs, faces);
    patches.append(&mut out.patches);
    out.patches = patches;
    write(&mut out, index, page, &labels, faces);
    out
}
