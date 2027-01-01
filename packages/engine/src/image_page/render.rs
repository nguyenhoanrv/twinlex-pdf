//! Paints over the text of a page's picture and writes the translation: the picture in the file stays as it is, small pictures cover the
//! old text, and the new one is real text, which can be searched and copied.

use std::collections::{HashMap, HashSet};

use mupdf::pdf::{PdfDocument, PdfPage};
use mupdf::{Point, Rect};
use serde_json::{Value, json};

use super::ink::{Color, Pixels};
use super::layout::{Block, Layout};
use super::place::{MIN_SCALE, Placement, Placer, bgr, exact, overlap, width};
use crate::drawing::{Canvas, Face, Faces, Run};
use crate::ocr::Bounds;
use crate::picture::page::{PagePicture, to_image};
use crate::picture::{Picture, Plane, filter, inpaint::inpaint};

/// How far a pixel of text is from the ground on a photo.
const TEXT: f64 = 25.0;

/// The translation of each block by its id.
pub type Outputs = HashMap<usize, String>;

/// A text as it was drawn.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub block: usize,
    pub bounds: Bounds,
    /// As a part of the font size of the source.
    pub scale: f64,
    pub text: String,
}

/// What goes on a page, and a report of it.
#[derive(Default)]
pub struct Rendering {
    /// Pictures without the old text, with their places in points.
    pub patches: Vec<([f64; 4], Picture)>,
    pub runs: Vec<Run>,
    pub drawn: Vec<Drawn>,
    pub warnings: Vec<Value>,
    /// Blocks that keep their text because no font has every character of the new one.
    pub refused: Vec<usize>,
}

impl Rendering {
    /// Puts everything on the page.
    pub fn commit(&self, document: &mut PdfDocument, page: &mut PdfPage, faces: &Faces) -> anyhow::Result<()> {
        let mut canvas = Canvas::new(document, page, faces)?;
        for (place, patch) in &self.patches {
            let [x0, y0, x1, y1] = place.map(|v| v as f32);
            canvas.image(&to_image(patch)?, &Rect::new(x0, y0, x1, y1))?;
        }
        for run in &self.runs {
            canvas.text(run)?;
        }
        Ok(canvas.commit()?)
    }

    pub fn warn(&mut self, page: usize, block: usize, kind: &str, text: &str) {
        let text: String = text.chars().take(60).collect();
        self.warnings.push(json!({"page": page + 1, "block": block, "type": kind, "text": text}));
    }
}

/// The text without tags and case, to tell whether a translation changes anything.
fn normalized(text: &str) -> String {
    crate::text::one_line(&super::without_tags(text)).to_lowercase()
}

/// The translation of a block that changes what the page shows.
pub fn change<'a>(block: &Block, outputs: &'a Outputs) -> Option<&'a str> {
    let output = outputs.get(&block.id).filter(|output| block.translate && !output.is_empty())?;
    (normalized(output) != normalized(&block.text)).then_some(output)
}

/// How far around the text of a block its edges blur into the ground.
pub fn margin(block: &Block) -> i64 {
    ((0.1 * block.style.size).round_ties_even() as i64).max(3)
}

pub fn parts(color: Color) -> [f32; 3] {
    color.map(|part| f32::from(part) / 255.0)
}

/// The picture without the text of the blocks in `edited`, and the boxes it was changed in. Text of other blocks stays whole.
fn erase(image: &Picture, layout: &Layout, edited: &HashSet<usize>) -> (Picture, Vec<[usize; 4]>) {
    let (w, h) = (image.width as i64, image.height as i64);
    let clipped = |b: &Pixels, pad: i64| [(b[0] - pad).clamp(0, w), (b[1] - pad).clamp(0, h), (b[2] + pad).clamp(0, w), (b[3] + pad).clamp(0, h)].map(|v| v as usize);
    let mut keep = Plane::<bool>::new(image.width, image.height, 1);
    for [x0, y0, x1, y1] in layout.blocks.iter().filter(|block| !edited.contains(&block.id)).flat_map(|block| &block.ink).map(|ink| clipped(ink, 0)) {
        (y0..y1).for_each(|y| keep.row_mut(y)[x0..x1.max(x0)].fill(true));
    }
    let (mut cleaned, mut patches) = (image.clone(), Vec::new());
    let mut gone = Plane::<u8>::new(image.width, image.height, 1);
    for block in layout.blocks.iter().filter(|block| edited.contains(&block.id)) {
        let is_flat = block.area.is_some_and(|area| layout.areas[area].flat.is_some());
        let ground = bgr(block.style.ground);
        for [x0, y0, x1, y1] in block.ink.iter().map(|ink| clipped(ink, margin(block))) {
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            patches.push([x0, y0, x1, y1]);
            if is_flat {
                for y in y0..y1 {
                    (x0..x1).filter(|x| !keep.row(y)[*x]).for_each(|x| cleaned.at_mut(x, y).copy_from_slice(&ground));
                }
                continue;
            }
            let mut marks = Plane::<u8>::new(x1 - x0, y1 - y0, 1);
            for y in y0..y1 {
                for x in (x0..x1).filter(|x| !keep.row(y)[*x]) {
                    let off: f32 = image.at(x, y).iter().zip(ground).map(|(a, b)| (f32::from(*a) - f32::from(b)).powi(2)).sum();
                    marks.row_mut(y - y0)[x - x0] = u8::from(f64::from(off.sqrt()) > TEXT);
                }
            }
            let marks = filter::dilate(&marks, 5);
            for y in y0..y1 {
                gone.row_mut(y)[x0..x1].iter_mut().zip(marks.row(y - y0)).for_each(|(gone, mark)| *gone |= mark);
            }
        }
    }
    if gone.data.contains(&1) {
        inpaint(&mut cleaned, &gone);
    }
    (cleaned, patches)
}

/// The words of a placed text as pieces of one weight, in points of the page.
fn runs(page: &PagePicture, block: &Block, placement: &Placement, faces: &Faces) -> Vec<Run> {
    let size = placement.size;
    let face = |is_bold| Face { is_bold, ..block.style.face };
    let blank = width(faces, " ", face(false), size);
    let mut runs = Vec::new();
    for (n, (start, words)) in placement.lines.iter().enumerate() {
        let (mut x, baseline) = (*start, placement.baseline + n as f64 * placement.pitch);
        for piece in words.chunk_by(|a, b| a.1 == b.1) {
            let text = piece.iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>().join(" ");
            let after = width(faces, &text, face(piece[0].1), size) + blank;
            let at = Point::new((page.origin.0 + x * page.pixel.0) as f32, (page.origin.1 + baseline * page.pixel.1) as f32);
            runs.push(Run::new(text, at, (size * page.pixel.1) as f32, face(piece[0].1), parts(block.style.color)));
            x += after;
        }
    }
    runs
}

/// Adds a warning for each text that left its area or the page, lies on another one, or is too small.
fn check(rendering: &mut Rendering, index: usize, page: &PagePicture, layout: &Layout, kept: &[Bounds]) {
    let whole = [0.0, 0.0, page.image.width as f64, page.image.height as f64];
    let is_outside = |b: &Bounds, of: &Bounds| b[0] < of[0] - 1.0 || b[1] < of[1] - 1.0 || b[2] > of[2] + 1.0 || b[3] > of[3] + 1.0;
    let drawn = rendering.drawn.clone();
    for (n, text) in drawn.iter().enumerate() {
        let area = layout.blocks.iter().find(|block| block.id == text.block).and_then(|block| block.area).map(|area| &layout.areas[area]);
        let mut issues = Vec::new();
        if text.scale < MIN_SCALE - 1e-6 {
            issues.push("small_text".to_owned());
        }
        if is_outside(&text.bounds, &whole) {
            issues.push("outside_page".to_owned());
        }
        if area.is_some_and(|area| area.flat.is_some() && is_outside(&text.bounds, &exact(&area.bounds))) {
            issues.push("outside_container".to_owned());
        }
        issues.extend(drawn[n + 1..].iter().filter(|other| overlap(&text.bounds, &other.bounds)).map(|other| format!("overlap_block_{}", other.block)));
        if kept.iter().any(|kept| overlap(&text.bounds, kept)) {
            issues.push("overlap_kept_text".to_owned());
        }
        issues.iter().for_each(|issue| rendering.warn(index, text.block, issue, &text.text));
    }
}

/// Draws the translations of the level blocks of page `index` (from 0).
pub fn render(index: usize, page: &PagePicture, layout: &Layout, outputs: &Outputs, faces: &Faces) -> Rendering {
    let mut out = Rendering::default();
    let changes: Vec<(&Block, &str)> = layout.blocks.iter().filter_map(|block| Some((block, change(block, outputs)?))).collect();
    if changes.is_empty() {
        return out;
    }
    let edited: HashSet<usize> = changes.iter().map(|(block, _)| block.id).collect();
    let (cleaned, patches) = erase(&page.image, layout, &edited);
    let place = |b: [usize; 4]| page.to_points(b.map(|v| v as f64));
    out.patches = patches.into_iter().map(|b| (place(b), cleaned.crop(b[0], b[1], b[2], b[3]))).collect();
    let mut placer = Placer::new(&page.image, layout, faces);
    for (block, text) in changes {
        let Some(placement) = placer.place(block, text) else { continue };
        let words = placement.lines.iter().flat_map(|(_, words)| words).map(|(word, _)| word.as_str());
        let text = words.collect::<Vec<_>>().join(" ");
        if placement.overflows {
            out.warn(index, block.id, "overflow", &text);
        }
        out.runs.extend(runs(page, block, &placement, faces));
        out.drawn.push(Drawn { block: block.id, bounds: placement.bounds, scale: placement.scale, text });
    }
    let kept = layout.blocks.iter().filter(|block| !edited.contains(&block.id)).flat_map(|block| block.ink.iter().map(exact));
    check(&mut out, index, page, layout, &kept.collect::<Vec<_>>());
    out
}
