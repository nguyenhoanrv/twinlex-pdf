//! From the lines read in a page's picture to the blocks to translate: a paragraph, a button, a table cell, a label. Each lies in one area
//! and has a style: colours, font, weight, size and alignment.

use std::sync::LazyLock;

use regex::Regex;
use twinlex_contracts::cjk::{has_cjk, is_cjk, join_cjk};

use super::areas::{Area, Areas, grid_cells, room};
use super::fit::{self, Match, Matches, Weight};
use super::ink::{self, Color, Pixels};
use crate::drawing::Face;
use crate::ocr::{Bounds, Line, Word};
use crate::picture::median;
use crate::picture::page::PagePicture;

/// A word of these alone is a sign: neither translated nor painted over.
const SIGNS: &str = "●○•◦·›»‹«▪■□★☆→←↑↓✓✔✗✘◆◇▶◀▲▼|¦";
/// A gap between two words of this many line heights makes two lines of them.
const GAP: f64 = 1.6;
/// Lines of one block have font sizes this much alike.
const SAME_SIZE: f64 = 1.15;
/// Sizes of Japanese lines vary more: one without tall characters measures smaller.
const SAME_SIZE_JAPANESE: f64 = 1.3;
const SAME_COLOR: f64 = 70.0;
/// Of the font size: lines further apart are two paragraphs.
const MAX_PITCH: f64 = 1.55;
/// Of the font size: how far the edges of aligned lines may be off.
const ALIGNED: f64 = 0.6;
/// Short texts tell little about the font, which is more often sans serif.
const SANS_FIRST: f64 = 0.02;
const SHORT_SANS_FIRST: f64 = 0.05;
const SHORT_LETTERS: usize = 8;
/// Of the middle size on the page: text from this size on is a title.
const LARGE: f64 = 1.6;

#[derive(Clone, Debug)]
pub struct Style {
    pub face: Face,
    pub color: Color,
    pub ground: Color,
    /// The font size in pixels.
    pub size: f64,
    /// How much wider the text is in the chosen font.
    pub width: f64,
    /// How well the font matches, up to 1.
    pub score: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    Text,
    Button,
    TableCell,
    Label,
    Sign,
}

impl Kind {
    /// As the model is told.
    pub fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Text => "text",
            Self::Button => "button",
            Self::TableCell => "table_cell",
            Self::Label => "label",
            Self::Sign => "symbol",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub id: usize,
    pub lines: Vec<Line>,
    pub text: String,
    /// The text with `<b>…</b>` around what is bold, when the rest is not.
    pub marked: String,
    /// Around the ink of all lines.
    pub bounds: Pixels,
    /// In points of the page.
    pub place: [f64; 4],
    pub area: Option<usize>,
    pub style: Style,
    pub align: Align,
    pub kind: Kind,
    pub translate: bool,
    /// From one baseline to the next.
    pub pitch: f64,
    /// Of the first line.
    pub baseline: f64,
    /// Around the ink of each line.
    pub ink: Vec<Pixels>,
    /// How far the block could grow.
    pub room: Pixels,
}

pub struct Layout {
    pub areas: Vec<Area>,
    /// In reading order.
    pub blocks: Vec<Block>,
}

/// A line with its measures.
struct Measured {
    line: Line,
    ink: Pixels,
    area: Option<usize>,
    color: Color,
    ground: Color,
    matches: Matches,
    strokes: Vec<Option<f64>>,
    is_sign: bool,
}

impl Measured {
    fn best_score(&self, is_serif: bool) -> Option<f64> {
        let scores = [false, true].into_iter().filter_map(|is_bold| fit::of(&self.matches, Face { is_serif, is_bold })).map(|m| m.score);
        scores.reduce(f64::max)
    }

    fn is_serif(&self) -> bool {
        self.best_score(true).is_some_and(|serif| serif > self.best_score(false).unwrap_or(-1.0) + SANS_FIRST)
    }

    /// A serif line is never taken as mixed.
    fn weight(&self) -> Weight {
        if self.strokes.is_empty() || self.strokes.len() != self.line.words.len() {
            return Weight::Plain;
        }
        fit::weight(&self.line.words, &self.strokes, !self.is_serif()).0
    }

    fn face(&self) -> Face {
        Face { is_serif: self.is_serif(), is_bold: self.weight() == Weight::Bold }
    }

    fn value(&self, face: Face, value: impl Fn(&Match) -> f64, missing: f64) -> f64 {
        if let Some(found) = fit::of(&self.matches, face) {
            return value(found);
        }
        let mut all: Vec<f64> = self.matches.iter().flatten().map(value).collect();
        if all.is_empty() { missing } else { median(&mut all) }
    }

    fn size(&self, face: Face) -> f64 {
        self.value(face, |found| found.size, (self.ink[3] - self.ink[1]) as f64)
    }

    fn baseline(&self, face: Face) -> f64 {
        self.value(face, |found| found.baseline, self.ink[3] as f64)
    }
}

/// What the grouping asks of a line again and again, worked out once.
struct Traits {
    size: f64,
    baseline: f64,
    weight: Weight,
    is_japanese: bool,
}

impl Traits {
    fn of(line: &Measured) -> Self {
        let face = line.face();
        Self { size: line.size(face), baseline: line.baseline(face), weight: line.weight(), is_japanese: has_cjk(&line.line.text) }
    }
}

// --- lines

/// Cuts lines at wide gaps, where two columns were read as one, and at signs. Returns each with whether it is a sign.
fn split_lines(lines: &[Line]) -> Vec<(Line, bool)> {
    let mut out = Vec::new();
    for line in lines {
        let height = line.bounds[3] - line.bounds[1];
        let mut runs: Vec<(Vec<Word>, bool)> = Vec::new();
        for word in &line.words {
            let is_sign = !word.text.is_empty() && word.text.chars().all(|c| SIGNS.contains(c));
            match runs.last_mut() {
                Some((run, kind)) if *kind == is_sign && word.bounds[0] - run[run.len() - 1].bounds[2] <= GAP * height => run.push(word.clone()),
                _ => runs.push((vec![word.clone()], is_sign)),
            }
        }
        if runs.len() <= 1 && !runs.first().is_some_and(|run| run.1) {
            out.push((line.clone(), false));
            continue;
        }
        for (words, is_sign) in runs {
            let left = words.iter().map(|word| word.bounds[0]).fold(f64::MAX, f64::min);
            let right = words.iter().map(|word| word.bounds[2]).fold(f64::MIN, f64::max);
            let text = join_cjk(words.iter().map(|word| word.text.as_str()));
            let part = Line { text, confidence: line.confidence, bounds: [left, line.bounds[1], right, line.bounds[3]], corners: None, words };
            out.push((part, is_sign));
        }
    }
    out
}

/// Where the line above ends and the one below starts, when their boxes reach into that of `line`.
fn reaching_in(line: &Bounds, others: impl Iterator<Item = Bounds>) -> (Option<f64>, Option<f64>) {
    let [x0, y0, x1, y1] = *line;
    let (mut above, mut below): (Option<f64>, Option<f64>) = (None, None);
    for [ox0, oy0, ox1, oy1] in others {
        if x1.min(ox1) - x0.max(ox0) <= 0.0 {
            continue;
        }
        if oy0 < y0 && y0 < oy1 && oy1 < y1 {
            above = Some(above.map_or(oy1, |v| v.max(oy1)));
        } else if y0 < oy0 && oy0 < y1 && y1 < oy1 {
            below = Some(below.map_or(oy0, |v| v.min(oy0)));
        }
    }
    (above, below)
}

fn measure(page: &PagePicture, areas: &mut Areas<'_>, line: Line, is_sign: bool, reach: (Option<f64>, Option<f64>)) -> Result<Measured, freetype::Error> {
    let area = (!is_sign).then(|| areas.of(&line.bounds));
    let flat = area.map(|n| &areas.found[n]).filter(|area| area.flat.is_some());
    let ground = flat.map_or_else(|| ink::around(&page.image, &line.bounds, 4).unwrap_or([255; 3]), |area| area.color);
    let nothing = Measured {
        ink: ink::rounded(&line.bounds),
        area,
        color: [0; 3],
        ground,
        matches: [None; 4],
        strokes: Vec::new(),
        is_sign,
        line,
    };
    let line = &nothing.line;
    let Some(found) = ink::measure(&page.image, &line.bounds, ground, &line.words, reach.0, reach.1) else { return Ok(nothing) };
    let (matches, strokes) = if is_sign { ([None; 4], Vec::new()) } else { fit::line(&line.words, &line.text, &found)? };
    Ok(Measured { ink: found.bounds, color: found.color, matches, strokes, ..nothing })
}

// --- groups of lines

fn color_distance(a: Color, b: Color) -> f64 {
    a.iter().zip(b).map(|(a, b)| (f64::from(*a) - f64::from(b)).powi(2)).sum::<f64>().sqrt()
}

/// Whether the next line of a Japanese paragraph belongs to it: the first line is indented by a character, the last is short. The general
/// rule compares with the first line, and would cut the paragraph after it. `None` leaves the decision to that rule.
fn japanese_step(group: &[&Measured], mode: Option<Align>, next: &Measured, size: f64, slack: f64) -> Option<Option<Align>> {
    let right = group.iter().map(|line| line.ink[2]).max()? as f64;
    let ends_inside = next.ink[2] as f64 <= right + slack;
    if let [first] = group {
        let indent = (first.ink[0] - next.ink[0]) as f64;
        return (mode.is_none() && (0.5 * size..=2.5 * size).contains(&indent) && ends_inside).then_some(Some(Align::Right));
    }
    if mode != Some(Align::Right) {
        return None;
    }
    let left = group[1..].iter().map(|line| line.ink[0]).min()?;
    let was_closed = (group[group.len() - 1].ink[2] as f64) < right - slack;
    let is_indented = (next.ink[0] - left).abs() as f64 > slack;
    Some(mode.filter(|_| !was_closed && !is_indented && ends_inside))
}

/// The alignment of the group with `next` as its next line, and the distance of their baselines; `None` when it does not belong there.
fn joined(group: &[(&Measured, &Traits)], mode: Option<Align>, (next, traits): (&Measured, &Traits)) -> Option<(Align, f64)> {
    let (last, before) = group[group.len() - 1];
    if next.area != last.area {
        return None;
    }
    let is_japanese = traits.is_japanese && before.is_japanese;
    let same_size = if is_japanese { SAME_SIZE_JAPANESE } else { SAME_SIZE };
    if before.size.max(traits.size) / before.size.min(traits.size).max(1e-6) > same_size || color_distance(last.color, next.color) > SAME_COLOR {
        return None;
    }
    if matches!((before.weight, traits.weight), (Weight::Bold, Weight::Plain) | (Weight::Plain, Weight::Bold)) {
        return None;
    }
    let size = (before.size + traits.size) / 2.0;
    let pitch = traits.baseline - before.baseline;
    if !(0.8 * size..=MAX_PITCH * size).contains(&pitch) {
        return None;
    }
    if group.len() >= 2 && pitch > 1.25 * (before.baseline - group[group.len() - 2].1.baseline) + 0.1 * size {
        return None;
    }
    let slack = ALIGNED * size;
    if is_japanese {
        let lines: Vec<&Measured> = group.iter().map(|(line, _)| *line).collect();
        if let Some(verdict) = japanese_step(&lines, mode, next, size, slack) {
            return verdict.map(|mode| (mode, pitch));
        }
    }
    let first = group[0].0;
    let fits = |mode: Align| {
        let off = match mode {
            Align::Left => (next.ink[0] - first.ink[0]) as f64,
            Align::Center => (next.ink[0] + next.ink[2]) as f64 / 2.0 - (first.ink[0] + first.ink[2]) as f64 / 2.0,
            Align::Right => (next.ink[2] - first.ink[2]) as f64,
        };
        off.abs() <= slack
    };
    let mode = mode.map_or_else(|| [Align::Left, Align::Center, Align::Right].into_iter().find(|mode| fits(*mode)), |mode| Some(mode).filter(|m| fits(*m)));
    mode.map(|mode| (mode, pitch))
}

/// Each line joins the group whose last line is the closest above it. Returns indices into `lines`.
fn group(lines: &[Measured]) -> Vec<Vec<usize>> {
    let traits: Vec<Option<Traits>> = lines.iter().map(|line| (!line.is_sign).then(|| Traits::of(line))).collect();
    let mut order: Vec<(usize, &Traits)> = traits.iter().enumerate().filter_map(|(n, traits)| Some((n, traits.as_ref()?))).collect();
    order.sort_by(|a, b| a.1.baseline.total_cmp(&b.1.baseline).then(lines[a.0].ink[0].cmp(&lines[b.0].ink[0])));
    let mut groups: Vec<(Vec<usize>, Option<Align>)> = Vec::new();
    for (n, next) in order {
        let mut best: Option<(usize, Align, f64)> = None;
        for (at, (members, mode)) in groups.iter().enumerate() {
            let members: Vec<(&Measured, &Traits)> = members.iter().filter_map(|m| Some((&lines[*m], traits[*m].as_ref()?))).collect();
            if let Some((mode, pitch)) = joined(&members, *mode, (&lines[n], next))
                && best.is_none_or(|(.., least)| pitch < least)
            {
                best = Some((at, mode, pitch));
            }
        }
        match best {
            Some((at, mode, _)) => {
                groups[at].0.push(n);
                groups[at].1 = Some(mode);
            }
            None => groups.push((vec![n], None)),
        }
    }
    let signs = (0..lines.len()).filter(|n| lines[*n].is_sign).map(|n| vec![n]);
    groups.into_iter().map(|(members, _)| members).chain(signs).collect()
}

// --- blocks

/// The blank between "~" and a number, which readers of pictures see.
fn close_up(text: &str) -> String {
    static APPROXIMATELY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"~\s+(\d)").expect("a valid pattern"));
    APPROXIMATELY.replace_all(text, "~$1").into_owned()
}

fn join(lines: &[Line]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for line in lines {
        let text = line.text.trim();
        let goes_on = |before: &String| {
            let mut ends = before.chars().rev();
            ends.next() == Some('-') && ends.next().is_some_and(char::is_alphabetic) && text.starts_with(char::is_lowercase)
        };
        match parts.last_mut().filter(|before| goes_on(before)) {
            Some(before) => before.push_str(text), // a word broken at its hyphen, which stays
            None => parts.push(text.to_owned()),
        }
    }
    close_up(&join_cjk(parts.iter().map(String::as_str)))
}

/// The text of the words with `<b>…</b>` around each run of bold ones.
fn mark_bold(words: &[Word], bold: &[bool]) -> String {
    let mut out = String::new();
    let (mut is_open, mut before) = (false, None);
    for (word, is_bold) in words.iter().zip(bold) {
        let blank = before.is_some_and(|c| !is_cjk(c)) && !word.text.chars().next().is_some_and(is_cjk);
        let blank = if blank { " " } else { "" };
        match (is_open, *is_bold) {
            (false, true) => out.extend([blank, "<b>"]),
            (true, false) => out.extend(["</b>", blank]),
            _ => out.push_str(blank),
        }
        is_open = *is_bold;
        out.push_str(&word.text);
        before = word.text.chars().last();
    }
    if is_open {
        out.push_str("</b>");
    }
    close_up(&out)
}

fn align(ink: &[Pixels], area: &Area, size: f64) -> Align {
    let slack = ALIGNED * size;
    if let [[x0, _, x1, _]] = ink {
        let (left, right) = (area.bounds[0] as f64, area.bounds[2] as f64);
        let off = (x0 + x1) as f64 / 2.0 - (left + right) / 2.0;
        let is_centered = ((x1 - x0) as f64) < 0.85 * (right - left) && off.abs() <= 0.03 * (right - left);
        return if is_centered { Align::Center } else { Align::Left };
    }
    let spread = |edge: &dyn Fn(&Pixels) -> f64| {
        let edges = ink.iter().map(edge);
        edges.clone().fold(f64::MIN, f64::max) - edges.fold(f64::MAX, f64::min)
    };
    if spread(&|b| b[0] as f64) <= slack {
        Align::Left
    } else if spread(&|b| (b[0] + b[2]) as f64 / 2.0) <= slack {
        Align::Center
    } else if spread(&|b| b[2] as f64) <= slack {
        Align::Right
    } else {
        Align::Left
    }
}

/// The font of a group of lines, how well it matches, how much wider it is, and the text with its bold parts marked when it has any.
fn style(group: &[&Measured], page_size: f64) -> (Face, f64, f64, Option<String>) {
    let characters = |line: &Measured| line.line.text.chars().count() as f64;
    let total: f64 = group.iter().map(|line| characters(line)).sum();
    let score = |is_serif| -> f64 { group.iter().map(|line| line.best_score(is_serif).unwrap_or(0.0).max(0.0) * characters(line)).sum() };
    let letters: usize = group.iter().map(|line| line.line.text.chars().filter(|c| c.is_alphabetic()).count()).sum();
    let size = median(&mut group.iter().map(|line| line.size(line.face())).collect::<Vec<_>>());
    let mut sans = score(false) + SANS_FIRST * total;
    if letters <= SHORT_LETTERS && size < LARGE * page_size {
        sans += SHORT_SANS_FIRST * total;
    }
    let is_serif = score(true) > sans;
    let words: Vec<Word> = group.iter().flat_map(|line| line.line.words.iter().cloned()).collect();
    let strokes = group.iter().flat_map(|line| {
        let count = line.line.words.len();
        if line.strokes.len() == count { line.strokes.clone() } else { vec![None; count] }
    });
    let (weight, bold) = fit::weight(&words, &strokes.collect::<Vec<_>>(), !is_serif);
    let face = Face { is_serif, is_bold: weight == Weight::Bold };
    let usable: Vec<(&Match, f64)> = group.iter().filter_map(|line| Some((fit::of(&line.matches, face)?, characters(line)))).collect();
    let weighed: f64 = usable.iter().map(|(found, n)| found.score * n).sum();
    let match_score = (weighed / usable.iter().map(|(_, n)| n).sum::<f64>().max(1.0)).max(0.0);
    let width = if usable.is_empty() { 1.0 } else { median(&mut usable.iter().map(|(found, _)| found.width).collect::<Vec<_>>()) };
    (face, match_score, width, (weight == Weight::Mixed).then(|| mark_bold(&words, &bold)))
}

fn has_letters(text: &str) -> bool {
    static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{Nl}\p{No}]").expect("a valid pattern"));
    LETTER.is_match(text)
}

fn block(page: &PagePicture, mut group: Vec<&Measured>, areas: &[Area], page_size: f64) -> Block {
    group.sort_by(|a, b| a.baseline(a.face()).total_cmp(&b.baseline(b.face())).then(a.ink[0].cmp(&b.ink[0])));
    let first = group[0];
    let (face, score, width, marked) = if first.is_sign { (fit::FACES[0], 0.0, 1.0, None) } else { style(&group, page_size) };
    let size = median(&mut group.iter().map(|line| line.size(face)).collect::<Vec<_>>());
    let mut pitches: Vec<f64> = group.windows(2).map(|pair| pair[1].baseline(face) - pair[0].baseline(face)).collect();
    let ink: Vec<Pixels> = group.iter().map(|line| line.ink).collect();
    let bounds = ink.iter().copied().reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).unwrap_or_default();
    let lines: Vec<Line> = group.iter().map(|line| line.line.clone()).collect();
    let text = join(&lines);
    Block {
        id: 0,
        marked: marked.unwrap_or_else(|| text.clone()),
        bounds,
        place: page.to_points(bounds.map(|v| v as f64)),
        area: first.area,
        style: Style { face, color: first.color, ground: first.ground, size, width, score },
        align: first.area.map_or(Align::Left, |area| align(&ink, &areas[area], size)),
        kind: if first.is_sign { Kind::Sign } else { Kind::Text },
        translate: !first.is_sign && has_letters(&text),
        pitch: if pitches.is_empty() { 1.25 * size } else { median(&mut pitches) },
        baseline: first.baseline(face),
        ink,
        room: bounds,
        lines,
        text,
    }
}

/// At most four words; Japanese has no blanks, so its characters count instead.
fn is_short(text: &str) -> bool {
    if has_cjk(text) { text.chars().count() <= 12 } else { text.split_whitespace().count() <= 4 }
}

/// Sets how far each block could grow, and what it is.
fn finish(blocks: &mut [Block], areas: &[Area]) {
    let mut sizes: Vec<f64> = blocks.iter().filter(|block| block.translate).map(|block| block.style.size).collect();
    let usual = if sizes.is_empty() { 1.0 } else { median(&mut sizes) };
    let grid = grid_cells(areas);
    let surface = |b: Pixels| ((b[2] - b[0]).max(0) * (b[3] - b[1]).max(0)) as f64;
    for block in blocks {
        let size = block.style.size;
        let area = block.area.map(|n| &areas[n]);
        let flat = area.filter(|area| area.flat.is_some());
        block.room = flat.map_or_else(
            || {
                let grow = (0.5 * size) as i64;
                let [x0, y0, x1, y1] = block.bounds;
                [x0 - grow, y0 - grow, x1 + grow, y1 + grow]
            },
            |area| room(area, block.bounds, ((0.2 * size) as i64).max(3)),
        );
        if block.kind == Kind::Sign {
            continue;
        }
        let is_single = block.lines.len() == 1;
        let is_button = flat.is_some_and(|area| !area.is_page && surface(area.bounds) <= 6.0 * surface(block.bounds));
        if size >= LARGE * usual {
            block.kind = Kind::Title;
        } else if area.is_some_and(|area| grid.contains(&area.id)) {
            block.kind = Kind::TableCell;
        } else if is_single && is_button {
            block.kind = Kind::Button;
        } else if is_single && is_short(&block.text) {
            block.kind = Kind::Label;
        }
    }
}

/// Cuts the page at gaps across, then down, and reads each part from the top and from the left.
fn reading_order(blocks: Vec<Block>) -> Vec<Block> {
    if blocks.len() <= 1 {
        return blocks;
    }
    let mut sizes: Vec<f64> = blocks.iter().map(|block| block.style.size).collect();
    sizes.sort_by(f64::total_cmp);
    let least = 0.5 * sizes[sizes.len() / 2];
    let cut = |blocks: &mut Vec<Block>, axis: usize| -> Option<Vec<Vec<Block>>> {
        blocks.sort_by_key(|block| block.bounds[axis]);
        let (mut parts, mut reach): (Vec<Vec<Block>>, _) = (vec![Vec::new()], blocks[0].bounds[axis + 2]);
        let starts: Vec<bool> = blocks
            .iter()
            .map(|block| {
                let is_start = (block.bounds[axis] - reach) as f64 >= least;
                reach = reach.max(block.bounds[axis + 2]);
                is_start
            })
            .collect();
        if !starts[1..].contains(&true) {
            return None;
        }
        for (block, is_start) in blocks.drain(..).zip(starts) {
            if is_start && !parts[parts.len() - 1].is_empty() {
                parts.push(Vec::new());
            }
            parts.last_mut()?.push(block);
        }
        Some(parts)
    };
    let mut out = Vec::with_capacity(blocks.len());
    let mut waiting = vec![blocks];
    while let Some(mut part) = waiting.pop() {
        if part.len() > 1 {
            if let Some(parts) = cut(&mut part, 1).or_else(|| cut(&mut part, 0)) {
                waiting.extend(parts.into_iter().rev());
                continue;
            }
            part.sort_by_key(|block| (block.bounds[1], block.bounds[0]));
        }
        out.append(&mut part);
    }
    out
}

/// The blocks of a page whose picture has been read.
pub fn analyze(page: &PagePicture, lines: &[Line]) -> Result<Layout, freetype::Error> {
    let mut areas = Areas::new(&page.image);
    let split = split_lines(lines);
    let bounds: Vec<Bounds> = split.iter().map(|(line, _)| line.bounds).collect();
    let mut measured = Vec::with_capacity(split.len());
    for (n, (line, is_sign)) in split.into_iter().enumerate() {
        let others = bounds.iter().enumerate().filter(|(at, _)| *at != n).map(|(_, other)| *other);
        let reach = reaching_in(&bounds[n], others);
        measured.push(measure(page, &mut areas, line, is_sign, reach)?);
    }
    let areas = areas.found;
    let mut sizes: Vec<f64> = measured.iter().filter(|line| !line.is_sign).map(|line| line.size(line.face())).collect();
    let page_size = if sizes.is_empty() { 1.0 } else { median(&mut sizes) };
    let groups = group(&measured);
    let mut blocks: Vec<Block> =
        groups.into_iter().map(|group| block(page, group.into_iter().map(|n| &measured[n]).collect(), &areas, page_size)).collect();
    finish(&mut blocks, &areas);
    let mut blocks = reading_order(blocks);
    blocks.iter_mut().enumerate().for_each(|(id, block)| block.id = id);
    Ok(Layout { areas, blocks })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, bounds: Bounds) -> Line {
        Line { text: text.into(), confidence: 0.99, bounds, corners: None, words: vec![Word { text: text.into(), bounds }] }
    }

    fn words(texts: &[&str]) -> Vec<Word> {
        texts.iter().map(|text| Word { text: (*text).into(), bounds: [0.0, 0.0, 1.0, 1.0] }).collect()
    }

    #[test]
    fn lines_and_words_are_joined_by_their_script() {
        let joined = |texts: &[&str]| join(&texts.iter().map(|text| line(text, [0.0; 4])).collect::<Vec<_>>());
        assert_eq!(joined(&["テキスト生成", "AIの利活用"]), "テキスト生成AIの利活用");
        assert_eq!(joined(&["Hello wor-", "ld again", "next"]), "Hello wor-ld again next");
        let japanese = words(&["テキスト生成", "AI", "の利活用", "Web", "API"]);
        assert_eq!(mark_bold(&japanese, &[false, true, true, false, false]), "テキスト生成<b>AIの利活用</b>Web API");
        let english = words(&["a", "b", "c", "d"]);
        assert_eq!(mark_bold(&english, &[false, true, true, false]), "a <b>b c</b> d");
        assert_eq!(mark_bold(&english, &[true, true, false, false]), "<b>a b</b> c d");
        assert_eq!(mark_bold(&english, &[false, false, false, true]), "a b c <b>d</b>");
        assert!(is_short("目的とスコープ") && is_short("Run tests"));
        assert!(!is_short("テキスト生成AIの利活用について社会的期待が高まる一方で") && !is_short("one two three four five"));
    }

    #[test]
    fn neighbours_that_reach_into_a_line_are_known() {
        let (upper, lower) = ([1779.0, 1004.0, 2392.0, 1058.0], [1779.0, 1047.0, 2299.0, 1105.0]);
        assert_eq!(reaching_in(&lower, [upper].into_iter()), (Some(1058.0), None));
        assert_eq!(reaching_in(&upper, [lower].into_iter()), (None, Some(1047.0)));
    }

    /// Lines of one size and colour, each with its left and right end and its top.
    fn groups(lines: &[(&str, i64, i64, i64)]) -> Vec<Vec<usize>> {
        let measured = |(text, x0, x1, y): &(&str, i64, i64, i64)| {
            let found = Match { score: 1.0, size: 40.0, width: 1.0, baseline: (y + 32) as f64 };
            let mut matches: Matches = [None; 4];
            matches[fit::FACES.iter().position(|face| !face.is_serif && !face.is_bold).unwrap()] = Some(found);
            Measured {
                line: line(text, [*x0 as f64, *y as f64, *x1 as f64, (y + 40) as f64]),
                ink: [*x0, *y, *x1, y + 40],
                area: Some(1),
                color: [0; 3],
                ground: [255; 3],
                matches,
                strokes: vec![None],
                is_sign: false,
            }
        };
        group(&lines.iter().map(measured).collect::<Vec<_>>())
    }

    #[test]
    fn japanese_paragraphs_have_an_indented_first_line() {
        let (first, middle, last) = (("日本語の段落の最初の行です", 268, 1409, 367), ("二行目は左端から始まる", 238, 1426, 418), ("最後の短い行。", 238, 900, 469));
        assert_eq!(groups(&[first, middle, last]), [[0, 1, 2]]);
        assert_eq!(groups(&[first, middle, last, ("次の段落の最初の行です", 268, 1409, 520)]), [vec![0, 1, 2], vec![3]], "after a short line");
        assert_eq!(groups(&[first, middle, ("次の段落の最初の行です", 268, 1409, 469)]), [vec![0, 1], vec![2]], "an indented line");
        assert_eq!(groups(&[first, ("短い二行目", 238, 700, 418)]), [[0, 1]]);
        let english = [("First line of an indented paragraph", 268, 1409, 367), ("short second", 238, 700, 418)];
        assert_eq!(groups(&english), [[0], [1]], "the rule is for Japanese alone");
    }
}
