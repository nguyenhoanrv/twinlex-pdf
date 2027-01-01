//! Finds room for the translation of a block: it stays in the area of the block and touches neither a drawing nor another text.

use std::collections::HashMap;

use super::ink::{Color, Pixels};
use super::layout::{Align, Block, Layout};
use crate::drawing::{Face, Faces};
use crate::ocr::Bounds;
use crate::picture::{Picture, Plane, Raster, filter};

/// The smallest font size, as a part of that of the source.
pub const MIN_SCALE: f64 = 0.70;
pub const SCALE_STEP: f64 = 0.03;
/// Font sizes to try: from that of the source down to [`MIN_SCALE`].
const SCALES: u32 = 11;
const WIDTHS: usize = 10;
/// How far letters reach above and below the baseline, as parts of the font size.
pub const ASCENT: f64 = 0.80;
pub const DESCENT: f64 = 0.25;
/// What differs this much from the ground is in the way: text, icons, thick borders.
pub const STRONG: u8 = 50;
/// What differs less is only in the way when it is a long line, which separates parts of the page.
const WEAK: u8 = 12;
const LINE: usize = 40;
/// So many of the pixels under a text may be in the way: noise.
const NOISE: f64 = 0.0015;

/// A word, and whether it is bold.
pub type StyledWord = (String, bool);

/// The words of a translation. Text in `<b>…</b>` is bold; other tags are dropped.
pub fn words(text: &str, is_bold: bool) -> Vec<StyledWord> {
    let (mut out, mut bold, mut rest) = (Vec::new(), is_bold, text);
    let mut add = |part: &str, bold: bool| out.extend(super::without_tags(part).split_whitespace().map(|word| (word.to_owned(), bold)));
    loop {
        let next = ["<b>", "</b>"].iter().filter_map(|tag| Some((rest.find(tag)?, *tag))).min();
        let Some((at, tag)) = next else { break };
        add(&rest[..at], bold);
        bold = tag == "<b>" || is_bold;
        rest = &rest[at + tag.len()..];
    }
    add(rest, bold);
    out
}

pub fn width(faces: &Faces, text: &str, face: Face, size: f64) -> f64 {
    f64::from(faces.width(face, text, 1.0)) * size
}

/// A text in the place found for it, in pixels.
#[derive(Clone, Debug)]
pub struct Placement {
    pub bounds: Bounds,
    pub size: f64,
    /// As a part of the font size of the source.
    pub scale: f64,
    /// The words of each line and where it starts.
    pub lines: Vec<(f64, Vec<StyledWord>)>,
    /// Of the first line.
    pub baseline: f64,
    pub pitch: f64,
    /// Nothing fits, not even at the smallest size.
    pub overflows: bool,
}

/// What is the same for every try to place a block.
struct Task<'a> {
    block: &'a Block,
    words: Vec<StyledWord>,
    /// Of each word, and of a blank, at font size 1.
    widths: Vec<f64>,
    blank: f64,
    center: f64,
    /// The only line stays in the middle of its button or cell.
    is_middle: bool,
    /// Around the block's own text, which is painted over.
    own: Option<Vec<Pixels>>,
    /// Distances to the edge of the area and to drawings.
    margin: f64,
    gap: f64,
    /// The widths to try.
    rooms: Vec<f64>,
}

/// The lines of a try: the numbers of the first word and of the one after the last, and the width.
type Lines = Vec<(usize, usize, f64)>;

pub struct Placer<'a> {
    faces: &'a Faces,
    layout: &'a Layout,
    width: f64,
    height: f64,
    /// Blurred a little, and blurred much.
    near: Picture,
    wide: Picture,
    /// The places of texts that are drawn already.
    taken: Vec<Bounds>,
    /// What is in the way, for each flat area.
    drawings: HashMap<usize, Plane<bool>>,
    /// Where text on the page's own ground may go to on the right and below: the margins are as wide as the left one of the source.
    right: f64,
    bottom: f64,
    left: f64,
}

fn grown(b: &Bounds, by: f64) -> Bounds {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

pub fn overlap(a: &Bounds, b: &Bounds) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

pub fn exact(bounds: &Pixels) -> Bounds {
    bounds.map(|v| v as f64)
}

/// The largest difference between two colours in one channel.
fn away(pixel: &[u8], color: &[u8]) -> u8 {
    pixel.iter().zip(color).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// As the pixels have it.
pub fn bgr([red, green, blue]: Color) -> [u8; 3] {
    [blue, green, red]
}

impl<'a> Placer<'a> {
    pub fn new(image: &Picture, layout: &'a Layout, faces: &'a Faces) -> Self {
        let (width, height) = (image.width as f64, image.height as f64);
        let edge = |side: usize, pick: fn(f64, f64) -> f64| layout.blocks.iter().map(|block| block.bounds[side] as f64).reduce(pick);
        let left = edge(0, f64::min).unwrap_or(0.0);
        Self {
            faces,
            layout,
            width,
            height,
            near: filter::blur(image, 1.0),
            wide: filter::blur(image, 12.0),
            taken: Vec::new(),
            drawings: HashMap::new(),
            right: (width - left).max(edge(2, f64::max).unwrap_or(width)),
            bottom: (height - left).max(edge(3, f64::max).unwrap_or(height)),
            left,
        }
    }

    /// What is drawn in a flat area.
    fn drawings(&mut self, area: usize) -> &Plane<bool> {
        let (near, wide, areas) = (&self.near, &self.wide, &self.layout.areas);
        self.drawings.entry(area).or_insert_with(|| {
            let (area, color) = (&areas[area], bgr(areas[area].color));
            let inside = |n: usize| area.flat.as_ref().is_some_and(|flat| flat.data[n]);
            let pixels = near.data.as_chunks::<3>().0.iter().zip(wide.data.as_chunks::<3>().0).enumerate();
            let mut strong = Vec::with_capacity(near.width * near.height);
            let mut weak = Vec::with_capacity(near.width * near.height);
            for (n, (pixel, around)) in pixels {
                let off = if inside(n) { 0 } else { away(pixel, &color) };
                strong.push(off > STRONG);
                // a ground that changes slowly (a gradient, a veil over a photo) differs from the colour but not from what is around it
                weak.push(off > WEAK && away(pixel, around) > WEAK / 2);
            }
            let lines = filter::long_lines(&Raster::from_data(near.width, near.height, 1, weak), LINE);
            strong.iter_mut().zip(lines.data).for_each(|(strong, line)| *strong |= line);
            Raster::from_data(near.width, near.height, 1, strong)
        })
    }

    /// Whether a text may go to `place`.
    fn is_free(&mut self, task: &Task<'_>, place: &Bounds) -> bool {
        let [x0, y0, x1, y1] = *place;
        let layout = self.layout;
        let area = task.block.area.map(|n| &layout.areas[n]);
        if x0 < 0.0 || y0 < 0.0 || x1 > self.width || y1 > self.height {
            return false;
        }
        if area.is_none_or(|area| area.is_page) && (x1 > self.right || y1 > self.bottom) {
            return false;
        }
        if self.taken.iter().any(|taken| overlap(&grown(place, 1.0), taken)) {
            return false;
        }
        let Some((n, area)) = task.block.area.zip(area).filter(|(_, area)| area.flat.is_some()) else {
            // on a photo nobody knows what is a drawing: only the other texts are in the way
            let others = layout.blocks.iter().filter(|block| block.id != task.block.id).flat_map(|block| &block.ink);
            return !others.into_iter().any(|ink| overlap(&grown(place, 1.0), &grown(&exact(ink), 2.0)));
        };
        let own = exact(&area.bounds);
        let m = task.margin;
        if !area.is_page && (x0 < own[0] + m || y0 < own[1] + m || x1 > own[2] - m || y1 > own[3] - m) {
            return false;
        }
        for other in layout.areas.iter().filter(|other| other.id != area.id && other.flat.is_some() && !other.is_page) {
            let b = exact(&other.bounds);
            if b[0] <= own[0] && b[1] <= own[1] && b[2] >= own[2] && b[3] >= own[3] {
                continue; // it goes around this one
            }
            let shared = (b[2].min(own[2]) - b[0].max(own[0])) * (b[3].min(own[3]) - b[1].max(own[1]));
            if shared > 0.25 * (own[2] - own[0]) * (own[3] - own[1]) {
                continue; // cells of one colour that run into each other look like one
            }
            if overlap(place, &b) {
                return false;
            }
        }
        let (w, h) = (self.width, self.height);
        let (left, top) = ((x0 - task.gap).floor().max(0.0) as usize, (y0 - task.gap).floor().max(0.0) as usize);
        let (right, bottom) = ((x1 + task.gap).ceil().min(w) as usize, (y1 + task.gap).ceil().min(h) as usize);
        let is_own = |x: usize, y: usize| {
            let (x, y) = (x as i64, y as i64);
            task.own.iter().flatten().any(|b| b[0] <= x && x < b[2] && b[1] <= y && y < b[3])
        };
        let drawings = self.drawings(n);
        let mut in_way = 0;
        for y in top..bottom {
            let row = drawings.row(y);
            in_way += (left..right).filter(|x| row[*x] && !is_own(*x, y)).count();
        }
        f64::from(in_way as u32) <= NOISE * (right.saturating_sub(left) * bottom.saturating_sub(top)).max(1) as f64
    }

    fn task<'b>(&self, block: &'b Block, words: Vec<StyledWord>) -> Task<'b> {
        let size = block.style.size;
        let [x0, y0, x1, y1] = exact(&block.bounds);
        let center = (x0 + x1) / 2.0;
        let flat = block.area.map(|n| &self.layout.areas[n]).filter(|area| area.flat.is_some());
        let inner = flat.filter(|area| !area.is_page).map(|area| exact(&area.bounds));
        let is_middle = block.lines.len() == 1
            && inner.is_some_and(|area| ((y0 + y1) / 2.0 - (area[1] + area[3]) / 2.0).abs() <= 0.08 * (area[3] - area[1]));
        let margin = (0.1 * size).max(2.0);
        let (left, right) = inner.map_or((self.left, self.right), |area| (area[0], area[2]));
        let room = match block.align {
            Align::Center => 2.0 * (center - left).min(right - center) - 2.0 * margin,
            Align::Right => x1 - left - margin,
            Align::Left => right - x0 - margin,
        };
        let least = (x1 - x0).max(1.0);
        let most = least.max(room);
        let step = (most - least) / (WIDTHS - 1) as f64;
        let mut rooms: Vec<f64> = (0..WIDTHS).map(|n| if n == WIDTHS - 1 { most } else { least + n as f64 * step }).collect();
        rooms.dedup();
        let own_margin = ((0.12 * size) as i64).max(3);
        let face = |is_bold| Face { is_bold, ..block.style.face };
        Task {
            widths: words.iter().map(|(word, is_bold)| width(self.faces, word, face(*is_bold), 1.0)).collect(),
            blank: width(self.faces, " ", face(false), 1.0),
            block,
            words,
            center,
            is_middle,
            own: flat.map(|_| block.ink.iter().map(|b| [b[0] - own_margin, b[1] - own_margin, b[2] + own_margin, b[3] + own_margin]).collect()),
            margin,
            gap: (0.12 * size).max(3.0),
            rooms,
        }
    }

    /// Puts the words on lines at most `room` wide. Also returns whether a single word is wider than that.
    fn wrap(task: &Task<'_>, room: f64, size: f64) -> (Lines, bool) {
        let (mut lines, mut is_too_wide): (Lines, _) = (Vec::new(), false);
        for (n, width) in task.widths.iter().enumerate() {
            let width = width * size;
            is_too_wide |= width > room;
            match lines.last_mut() {
                Some((_, end, filled)) if *filled + (task.blank * size + width) <= room => (*end, *filled) = (n + 1, *filled + (task.blank * size + width)),
                _ => lines.push((n, n + 1, width)),
            }
        }
        (lines, is_too_wide)
    }

    fn laid_out(task: &Task<'_>, lines: &Lines, scale: f64, overflows: bool) -> Placement {
        let block = task.block;
        let size = block.style.size * scale;
        let pitch = if block.lines.len() > 1 { block.pitch * scale } else { 1.25 * size };
        let more = (lines.len() - 1) as f64 * pitch;
        let baseline = if task.is_middle { block.baseline - more / 2.0 } else { block.baseline };
        let [x0, _, x1, _] = exact(&block.bounds);
        let start = |width: f64| match block.align {
            Align::Center => task.center - width / 2.0,
            Align::Right => x1 - width,
            Align::Left => x0,
        };
        let widest = lines.iter().map(|line| line.2).fold(0.0, f64::max);
        let left = start(widest);
        Placement {
            bounds: [left, baseline - ASCENT * size, left + widest, baseline + more + DESCENT * size],
            size,
            scale,
            lines: lines.iter().map(|(from, to, width)| (start(*width), task.words[*from..*to].to_vec())).collect(),
            baseline,
            pitch,
            overflows,
        }
    }

    /// The place for `text`, which no later text may take. `None` when it has no words.
    ///
    /// The font keeps its size while there is room to the side. Then it shrinks, first with the number of lines of the source, then with more
    /// lines.
    pub fn place(&mut self, block: &Block, text: &str) -> Option<Placement> {
        let words = words(text, block.style.face.is_bold);
        if words.is_empty() {
            return None;
        }
        let task = self.task(block, words);
        let mut found = None;
        'search: for most_lines in [block.lines.len(), usize::MAX] {
            for step in 0..SCALES {
                let scale = 1.0 - SCALE_STEP * f64::from(step);
                for room in &task.rooms {
                    let (lines, is_too_wide) = Self::wrap(&task, *room, block.style.size * scale);
                    if is_too_wide || lines.len() > most_lines {
                        continue;
                    }
                    let placement = Self::laid_out(&task, &lines, scale, false);
                    if self.is_free(&task, &placement.bounds) {
                        found = Some(placement);
                        break 'search;
                    }
                }
            }
        }
        let placement = found.unwrap_or_else(|| {
            let room = task.rooms.last().copied().unwrap_or_default();
            Self::laid_out(&task, &Self::wrap(&task, room, block.style.size * MIN_SCALE).0, MIN_SCALE, true)
        });
        self.taken.push(placement.bounds);
        Some(placement)
    }
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn bold_words_are_told_from_their_tags() {
        let found = |text, bold| words(text, bold).into_iter().map(|(word, bold)| if bold { word.to_uppercase() } else { word }).collect::<Vec<_>>().join(" ");
        assert_eq!(found("chạy <b>bài thử</b> ngay", false), "chạy BÀI THỬ ngay");
        assert_eq!(found("chạy <b>bài</b> ngay", true), "CHẠY BÀI NGAY", "the text around is bold itself");
        assert_eq!(found("a <i>b</i>\n c", false), "a b c");
        assert_eq!(found("<b></b>", false), "");
    }
}
