//! Draws a contents page again in Vietnamese, with the columns of the source.
//!
//! On a copy of the source page the titles are erased and drawn anew; section numbers and everything else stay. Where the page number follows
//! its title, it moves along with a longer one; where page numbers are aligned to the right, the title becomes smaller or takes the lines it
//! had. Leader dots are drawn again with the same distance, so that they still stand in columns. On a scan all of this happens in its picture
//! ([`scan`]).

use mupdf::pdf::PdfDocument;
use mupdf::{Point, Rect};

use super::cells::{Cell, Leader, dot_count};
use super::entries::{Entry, Heading};
use super::translate::Translations;
use super::{ContentsPage, Part, scan};
use crate::drawing::erase::{What, erase};
use crate::drawing::{Canvas, Faces, Run, grown, wrap};

/// Titles become smaller down to this part of their size, in steps.
const SMALLEST: f32 = 0.68;
const STEP: f32 = 0.04;
/// The least distance from a title to its page number (in em).
const MIN_GAP: f32 = 0.8;

/// A text on the baseline `base`, in the style of a cell.
#[derive(Clone, Debug)]
pub struct Text {
    pub text: String,
    pub x: f32,
    pub base: f32,
    pub size: f32,
    pub like: Cell,
}

/// A row of leader dots.
#[derive(Clone, Debug)]
pub struct Dots {
    /// The middle of each dot.
    pub centers: Vec<f32>,
    pub base: f32,
    pub radius: f32,
    pub color: [f32; 3],
}

/// What changes for one title.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub erase: Vec<Cell>,
    /// Drawn leader dots to erase.
    pub erase_drawn: Option<Rect>,
    pub texts: Vec<Text>,
    /// The page number, when it moves.
    pub page: Option<Text>,
    pub dots: Option<Dots>,
}

fn sizes(size: f32) -> impl Iterator<Item = f32> {
    let steps = ((1.0 - SMALLEST) / STEP).round() as usize;
    (0..=steps).map(move |step| size * (1.0 - step as f32 * STEP))
}

/// The dots between `start` and `stop`, in the grid of the old ones.
fn plan_dots(old: &Cell, start: f32, stop: f32, base: f32) -> Dots {
    let (pitch, radius, origin) = match old.leader {
        Some(Leader::Drawn { pitch, radius }) => (pitch, radius, old.bounds.x0 + radius),
        _ => {
            let (count, dot) = (dot_count(&old.text), 0.25 * old.size);
            let between = (old.bounds.x1 - old.bounds.x0 - dot) / (count.max(2) - 1) as f32;
            let pitch = if count > 1 { between.max(1.2 * dot) } else { 2.0 * dot };
            (pitch, 0.07 * old.size, old.bounds.x0 + dot / 2.0)
        }
    };
    let first = ((start - origin) / pitch).ceil().max(0.0) as usize;
    let centers = (first..).map(|k| origin + k as f32 * pitch).take_while(|x| *x <= stop).collect();
    Dots { centers, base, radius, color: old.style.color }
}

/// `None` when the title does not fit even at its smallest, or has a character the fonts lack.
pub fn plan_entry(entry: &Entry, text: &str, page: &ContentsPage, faces: &Faces, is_scan: bool) -> Option<Plan> {
    let (first, number) = (&entry.lines[0], &entry.page);
    let face = first.style.face;
    if !faces.can_show(face, text) {
        return None;
    }
    // on a scan its ink moves, and is not written again
    let ink = number.bounds.x1 - number.bounds.x0;
    let number_width = if is_scan { ink } else { faces.width(number.style.face, number.text.trim(), number.size) };
    for size in sizes(first.size) {
        let width = |text: &str| faces.width(face, text, size);
        let right = if entry.is_aligned { number.bounds.x0 - MIN_GAP * size } else { entry.limit };
        let room = |line: usize| Some(right - entry.lines.get(line)?.bounds.x0);
        let Some(lines) = wrap(text, room, width) else { continue };
        let last = &entry.lines[lines.len() - 1];
        let end = last.bounds.x0 + width(&lines[lines.len() - 1]);
        let number_x = if entry.is_aligned { number.bounds.x0 } else { end + page.gap.max(MIN_GAP * size) };
        // the digits of the fonts are a little wider than most: aligned numbers may go that much further
        if number_x + number_width > entry.limit.max(number.bounds.x1 + 0.15 * size) + 0.5 {
            continue;
        }
        let moves = (number_x - number.bounds.x0).abs() > 0.3 || (last.base - number.base).abs() > 0.3;
        let mut erase = entry.lines.clone();
        if let Some(line) = erase.last_mut().filter(|_| is_scan) {
            line.bounds.x1 = line.bounds.x1.max(number.bounds.x0 - 0.5 * first.size); // the boxes of an OCR often end before the ink
        }
        erase.extend(moves.then(|| number.clone()));
        let (mut erase_drawn, mut dots) = (None, None);
        if let Some(leader) = &entry.leader {
            match leader.leader {
                Some(Leader::Drawn { .. }) => erase_drawn = Some(leader.bounds),
                _ => erase.push(leader.clone()),
            }
            dots = Some(plan_dots(leader, end + 0.5 * size, number_x - 0.5 * size, last.base));
        }
        let text_of = |(line, text): (&Cell, String)| Text { text, x: line.bounds.x0, base: line.base, size, like: first.clone() };
        let texts = entry.lines.iter().zip(lines.iter().cloned()).map(text_of).collect();
        let moved = || Text { text: number.text.trim().to_owned(), x: number_x, base: last.base, size: number.size, like: number.clone() };
        return Some(Plan { erase, erase_drawn, texts, page: moves.then(moved), dots });
    }
    None
}

pub fn plan_heading(heading: &Heading, text: &str, page: &ContentsPage, faces: &Faces) -> Option<Plan> {
    let line = &heading.line;
    let face = line.style.face;
    if !faces.can_show(face, text) {
        return None;
    }
    // text at the right margin, such as the head of an odd page, keeps its right edge and grows to the left
    let is_at_right = line.bounds.x1 > heading.limit - 6.0;
    let left = line.bounds.x0.min(page.width - heading.limit) - 0.5;
    for size in sizes(line.size) {
        let width = faces.width(face, text, size);
        let x = if is_at_right { line.bounds.x1 - width } else { line.bounds.x0 };
        if if is_at_right { x >= left } else { x + width <= heading.limit } {
            let text = Text { text: text.to_owned(), x, base: line.base, size, like: line.clone() };
            return Some(Plan { erase: vec![line.clone()], texts: vec![text], ..Plan::default() });
        }
    }
    None
}

/// The changes of a page, and the parts that do not fit and stay as they are.
pub fn plan_page(page: &ContentsPage, translations: &Translations, faces: &Faces, is_scan: bool) -> (Vec<Plan>, Vec<Part>) {
    let (mut plans, mut left) = (Vec::new(), Vec::new());
    for (part, _) in page.parts() {
        let plan = translations.get(&part).and_then(|text| match part {
            Part::Heading(i) => plan_heading(&page.headings[i], text, page, faces),
            Part::Entry(i) => plan_entry(&page.entries[i], text, page, faces, is_scan),
        });
        match plan {
            Some(plan) => plans.push(plan),
            None => left.push(part),
        }
    }
    (plans, left)
}

/// Draws texts and dots on page `index` of `document`. The page numbers of a scan that move are ink, and not text.
pub fn draw(document: &mut PdfDocument, index: i32, page: &ContentsPage, plans: &[Plan], faces: &Faces, is_scan: bool) -> anyhow::Result<()> {
    let mut target = document.load_pdf_page(index)?;
    let mut canvas = Canvas::new(document, &mut target, faces)?;
    let frame = &page.frame;
    for plan in plans {
        for text in plan.texts.iter().chain(plan.page.as_ref().filter(|_| !is_scan)) {
            let at = frame.to_page(Point::new(text.x, text.base));
            let style = &text.like.style;
            let run = Run::new(text.text.clone(), at, text.size, style.face, style.color);
            canvas.text(&Run { is_italic: style.is_italic, angle: frame.angle, ..run })?;
        }
        if let Some(dots) = &plan.dots {
            let centers = dots.centers.iter().map(|x| frame.to_page(Point::new(*x, dots.base - dots.radius)));
            canvas.dots(&centers.collect::<Vec<_>>(), dots.radius, dots.color);
        }
    }
    canvas.commit()?;
    Ok(())
}

/// Redraws page `index` of `document`, a copy of the page of the source, whose text is text and not a picture. Returns what stays as it is.
pub fn redraw(
    document: &mut PdfDocument,
    index: i32,
    page: &ContentsPage,
    translations: &Translations,
    faces: &Faces,
) -> anyhow::Result<Vec<Part>> {
    let (plans, left) = plan_page(page, translations, faces, false);
    // a little narrower than the line: the letters of its neighbours may reach into it
    let text = plans.iter().flat_map(|plan| &plan.erase).map(|cell| grown(cell.bounds, 0.3, -0.5));
    erase(&mut document.load_pdf_page(index)?, text, What::Text)?;
    let drawn = plans.iter().filter_map(|plan| plan.erase_drawn).map(|area| grown(area, 0.8, 0.8));
    erase(&mut document.load_pdf_page(index)?, drawn, What::TextAndLineArt)?;
    draw(document, index, page, &plans, faces, false)?;
    Ok(left)
}

/// As [`redraw`], for a page whose text is a picture under the layer of an OCR.
pub fn redraw_scan(
    document: &mut PdfDocument,
    index: i32,
    page: &mut ContentsPage,
    translations: &Translations,
    faces: &Faces,
) -> anyhow::Result<Vec<Part>> {
    let picture = scan::Scan::read(&document.load_pdf_page(index)?)?;
    picture.measure(page, faces);
    let (plans, left) = plan_page(page, translations, faces, true);
    let whole = document.load_pdf_page(index)?.bounds()?;
    erase(&mut document.load_pdf_page(index)?, [whole], What::Text)?; // the source language must not be found by a search
    let erased: Vec<&Cell> = plans.iter().flat_map(|plan| &plan.erase).collect();
    let moved: Vec<(&Cell, Point)> = plans.iter().filter_map(|plan| plan.page.as_ref()).map(|to| (&to.like, Point::new(to.x, to.base))).collect();
    picture.paint(document, index, &page.frame, &erased, &moved, faces)?;
    draw(document, index, page, &plans, faces, true)?;
    Ok(left)
}
