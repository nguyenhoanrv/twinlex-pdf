//! Numbered lists with items of different sizes.
//!
//! BabelDOC gives each item of a list, which is a paragraph of its own, a box as wide as its English line. A longer Vietnamese item comes out
//! smaller than its neighbours, with free space to its right. When that happens to one item, the whole list is drawn again in one size:
//! each number and each text where the source has them, widened to the right.

use std::sync::LazyLock;

use mupdf::pdf::PdfDocument;
use mupdf::{Error, Point, Rect};
use regex::Regex;

use super::{Edit, Kind, Page, Paragraph, SCALES, area_of, areas_of, face_of, is_bold, is_special, obstacles};
use crate::drawing::erase::{What, erase};
use crate::drawing::page_text::dominant;
use crate::drawing::{Canvas, Face, Faces, PageText, Run, Span, grown, holds_point, place_of};
use crate::layout::split::{COLUMN_TOLERANCE, Line, Word, item_starts, lines_of, marker, middle};

/// A list with an item below this part of its source size is drawn again.
const UNEVEN: f32 = 0.95;
/// How far letters reach above and below the baseline, as parts of their size.
const ABOVE: f32 = 0.8;
const BELOW: f32 = 0.2;

/// `Title ........ 06`
static LEADER_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\.\s*|…){3,}\s*(\d{1,4})$").expect("a valid pattern"));
static LEADER_ONLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[.…\s]*\d{1,4}$").expect("a valid pattern"));

/// A paragraph that is one line of the source.
#[derive(Clone)]
pub(super) struct Item {
    paragraph: Paragraph,
    line: Line,
    /// For a line of a contents list: the page number at its end, where that ends, and the paragraphs that hold only the dots and the number.
    folio: Option<Folio>,
}

#[derive(Clone)]
struct Folio {
    number: String,
    end: f32,
    others: Vec<Paragraph>,
}

impl Item {
    /// Where the text starts, after the number.
    fn column(&self) -> f64 {
        self.line.words[1].edges[0]
    }

    /// The number in front.
    fn number(&self) -> Option<u32> {
        if self.line.words.len() > 1 { marker(&self.line.words[0].text) } else { None }
    }
}

fn one_line_items(page: &Page<'_>, here: &[Paragraph]) -> Result<Vec<Item>, Error> {
    let word = |word: crate::drawing::page_text::Word| {
        let Rect { x0, y0, x1, y1 } = word.bounds;
        Word { edges: [x0, y0, x1, y1].map(f64::from), text: word.text }
    };
    let words: Vec<Word> = page.text.words().into_iter().map(word).collect();
    let (leaders, texts): (Vec<&Paragraph>, Vec<&Paragraph>) = here.iter().partition(|one| LEADER_ONLY.is_match(&one.source));
    let mut items = Vec::new();
    for paragraph in texts.into_iter().filter(|paragraph| !paragraph.is_title) {
        let area = grown(area_of(&page.page, &paragraph.place)?, 1.0, 1.0);
        let is_inside = |word: &&Word| {
            let (x, y) = middle(word.edges);
            holds_point(&area, Point::new(x as f32, y as f32))
        };
        let mut lines = lines_of(words.iter().filter(is_inside).cloned().collect());
        if lines.len() != 1 {
            continue;
        }
        let line = lines.remove(0);
        let is_level = |y0: f64, y1: f64| line.edges[1] < (y0 + y1) / 2.0 && (y0 + y1) / 2.0 < line.edges[3];
        let mut row: Vec<&Word> =
            words.iter().filter(|word| is_level(word.edges[1], word.edges[3]) && word.edges[0] >= line.edges[0] - 1.0).collect();
        row.sort_by(|a, b| a.edges[0].total_cmp(&b.edges[0]));
        let text = row.iter().map(|word| &word.text[..]).collect::<Vec<_>>().join(" ");
        let mut folio = None;
        if let Some(found) = LEADER_END.captures(&text) {
            let mut others = Vec::new();
            for leader in &leaders {
                let area = area_of(&page.page, &leader.place)?;
                if is_level(area.y0.into(), area.y1.into()) {
                    others.push((*leader).clone());
                }
            }
            let end = row.iter().map(|word| word.edges[2] as f32).fold(0.0, f32::max);
            folio = Some(Folio { number: found[1].to_owned(), end, others });
        }
        items.push(Item { paragraph: paragraph.clone(), line, folio });
    }
    Ok(items)
}

/// The numbered lists of a page whose items are one line each, with the lines without a number between them.
pub(super) fn lists_of(page: &Page<'_>, here: &[Paragraph]) -> Result<Vec<Vec<Item>>, Error> {
    let (mut numbered, others): (Vec<Item>, Vec<Item>) = one_line_items(page, here)?.into_iter().partition(|item| item.number().is_some());
    numbered.sort_by(|a, b| {
        a.column().round_ties_even().total_cmp(&b.column().round_ties_even()).then(a.line.edges[1].total_cmp(&b.line.edges[1]))
    });
    let starts = item_starts(&numbered.iter().map(|item| item.line.clone()).collect::<Vec<_>>());
    let mut lists: Vec<Vec<Item>> = Vec::new();
    for (_, item) in numbered.into_iter().enumerate().filter(|(index, _)| starts.contains(index)) {
        let follows = |last: &Item| {
            (item.column() - last.column()).abs() <= COLUMN_TOLERANCE && item.number() == last.number().map(|number| number + 1)
        };
        match lists.last_mut().filter(|list| list.last().is_some_and(follows)) {
            Some(list) => list.push(item),
            None => lists.push(vec![item]),
        }
    }
    for list in &mut lists {
        let (column, top, last) = (list[0].column(), list[0].line.edges[1], list[list.len() - 1].line.edges);
        let bottom = last[3] + 1.5 * (last[3] - last[1]);
        let between = others.iter().filter(|item| {
            let [x, y, ..] = item.line.edges;
            (x - column).abs() <= COLUMN_TOLERANCE && top < y && y < bottom
        });
        list.extend(between.cloned());
    }
    Ok(lists)
}

/// Where a piece of an item is drawn.
#[derive(Clone, Copy)]
enum Start {
    At(f32),
    /// It ends here: numbers that are aligned at the right.
    EndAt(f32),
    /// Right after the piece before it.
    Next,
}

struct Piece {
    start: Start,
    text: String,
    is_bold: bool,
    color: [f32; 3],
}

/// How an item is drawn.
struct Plan<'a> {
    item: &'a Item,
    /// Where BabelDOC drew it.
    own: Vec<Rect>,
    baseline: f32,
    /// In the source.
    size: f32,
    is_serif: bool,
    pieces: Vec<Piece>,
    /// Its size now, as a part of the one in the source.
    scale: f32,
    /// How far it may reach.
    right: f32,
}

/// `None` when the item has parts that a plain font cannot show, or its number did not survive the translation.
fn plan<'a>(page: &Page<'_>, out: &PageText, own: Vec<Rect>, item: &'a Item, is_right_aligned: bool) -> Result<Option<Plan<'a>>, Error> {
    let mut spans = page.text.spans_in(&area_of(&page.page, &item.paragraph.place)?);
    let drawn: Vec<Span> = own.iter().flat_map(|area| out.spans_in(area)).collect();
    spans.sort_by(|a, b| a.origin.x.total_cmp(&b.origin.x));
    let length = |span: &Span| span.text.trim().chars().count();
    let longest = spans.iter().map(length).max();
    // the style of the text, not of the number
    let (Some(first), Some(main)) = (spans.first(), spans.iter().find(|span| Some(length(span)) == longest)) else { return Ok(None) };
    // a numbered list of code keeps BabelDOC's version
    if spans.iter().any(|span| is_special(span) || span.is_monospaced) {
        return Ok(None);
    }
    let Some(now) = dominant(&drawn) else { return Ok(None) };

    let mut text = item.paragraph.translation.trim();
    if let Some(folio) = &item.folio {
        // the dots and the number are drawn where the source has them
        let is_filler = |c: char| c == '.' || c == '…' || c.is_whitespace();
        text = text.strip_suffix(&folio.number[..]).unwrap_or(text).trim_end_matches(is_filler);
    }
    let piece = |start, text: &str, style: &Span| Piece { start, text: text.trim().to_owned(), is_bold: is_bold(style), color: style.color };
    let label = text.split_once(':').filter(|_| is_bold(first) && !is_bold(main) && first.text.trim().ends_with(':'));
    let pieces = if item.number().is_some() {
        let number = &item.line.words[0];
        let Some(rest) = text.strip_prefix(&number.text[..]) else { return Ok(None) };
        let start = if is_right_aligned { Start::EndAt(number.edges[2] as f32) } else { Start::At(number.edges[0] as f32) };
        vec![piece(start, &number.text, first), piece(Start::At(item.column() as f32), rest, main)]
    } else if let Some((label, rest)) = label {
        vec![piece(Start::At(first.origin.x), &format!("{label}:"), first), piece(Start::Next, rest, main)] // "Extra: ..."
    } else {
        vec![piece(Start::At(first.origin.x), text, main)]
    };
    let is_serif = face_of(main).is_serif;
    Ok(Some(Plan { item, own, baseline: main.origin.y, size: main.size, is_serif, pieces, scale: now.size / main.size, right: 0.0 }))
}

impl Plan<'_> {
    fn face(&self, is_bold: bool) -> Face {
        Face { is_serif: self.is_serif, is_bold }
    }

    /// Where each piece starts and how wide it is at font size `size`.
    fn placed(&self, size: f32, faces: &Faces) -> Vec<(&Piece, f32, f32)> {
        let mut placed: Vec<(&Piece, f32, f32)> = Vec::new();
        for piece in &self.pieces {
            let width = faces.width(self.face(piece.is_bold), &piece.text, size);
            let x = match piece.start {
                Start::At(x) => x,
                Start::EndAt(end) => end - width,
                Start::Next => placed.last().map_or(0.0, |(_, x, width)| x + width + 0.25 * size),
            };
            placed.push((piece, x, width));
        }
        placed
    }

    /// Whether everything fits at `scale` of the source size, for a line of a contents list with a few dots and the page number.
    fn fits(&self, scale: f32, faces: &Faces) -> bool {
        let size = self.size * scale;
        let tail = self.item.folio.as_ref().map_or(0.0, |folio| faces.width(self.face(false), &format!(" ... {}", folio.number), size));
        self.placed(size, faces).iter().all(|(_, x, width)| x + width + tail <= self.right)
    }

    /// Draws the item and returns its area.
    fn draw(&self, canvas: &mut Canvas<'_>, scale: f32, faces: &Faces) -> Result<Rect, Error> {
        let size = self.size * scale;
        let placed = self.placed(size, faces);
        let at = |x| Point::new(x, self.baseline);
        let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
        for (piece, x, width) in &placed {
            canvas.text(&Run::new(&piece.text[..], at(*x), size, self.face(piece.is_bold), piece.color))?;
            (left, right) = (left.min(*x), right.max(x + width));
        }
        if let (Some(folio), Some(last)) = (&self.item.folio, self.pieces.last()) {
            let face = self.face(false);
            let number = folio.end - faces.width(face, &folio.number, size);
            let count = ((number - right - 0.6 * size) / faces.width(face, ".", size)).max(0.0) as usize;
            let dots = ".".repeat(count);
            let start = number - 0.3 * size - faces.width(face, &dots, size);
            canvas.text(&Run::new(dots, at(start), size, face, last.color))?;
            canvas.text(&Run::new(&folio.number[..], at(number), size, face, last.color))?;
            right = folio.end;
        }
        Ok(Rect::new(left, self.baseline - ABOVE * size, right, self.baseline + BELOW * size))
    }
}

/// Draws a list again on the one page of `target`. `None` when it is even already, or cannot be drawn better.
pub(super) fn redraw(page: &Page<'_>, target: &mut PdfDocument, items: &[Item]) -> Result<Option<Vec<Edit>>, Error> {
    let mut out = target.load_pdf_page(0)?;
    let (text, faces) = (PageText::read(&out)?, page.faces);
    let numbers = items.iter().filter(|item| item.number().is_some()).map(|item| item.line.words[0].edges);
    let spread = |edge: usize| {
        let (low, high) =
            numbers.clone().map(|edges| edges[edge]).fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), x| (low.min(x), high.max(x)));
        high - low
    };
    let is_right_aligned = spread(2) < spread(0);
    let mut plans = Vec::new();
    for item in items {
        let mut own = areas_of(&out, &item.paragraph.drawn)?;
        for other in item.folio.iter().flat_map(|folio| &folio.others) {
            own.extend(areas_of(&out, &other.drawn)?);
        }
        let Some(plan) = plan(page, &text, own, item, is_right_aligned)? else { return Ok(None) };
        plans.push(plan);
    }
    let has_folios = items.iter().any(|item| item.folio.is_some());
    let smallest = plans.iter().map(|plan| plan.scale).fold(f32::INFINITY, f32::min);
    if smallest >= UNEVEN && !has_folios {
        return Ok(None);
    }

    let own: Vec<Rect> = plans.iter().flat_map(|plan| plan.own.iter().copied()).collect();
    let others = obstacles(&out, &text, &own)?;
    let whole = out.bounds()?;
    let left = items.iter().map(|item| item.line.edges[0] as f32).fold(f32::INFINITY, f32::min);
    for plan in &mut plans {
        let (low, high) = (plan.baseline + BELOW * plan.size, plan.baseline - ABOVE * plan.size);
        let start = match plan.pieces[0].start {
            Start::At(x) => x,
            _ => plan.item.line.edges[0] as f32,
        };
        let end = plan.item.folio.as_ref().map_or(whole.x1 - (left - whole.x0), |folio| folio.end);
        let on_line = others.iter().filter(|other| other.y1 > high && other.y0 < low && other.x0 > start + 1.0);
        plan.right = on_line.map(|other| other.x0 - 2.0).fold(end, f32::min);
    }
    let Some(scale) = SCALES.into_iter().find(|scale| plans.iter().all(|plan| plan.fits(*scale, faces))) else { return Ok(None) };
    if scale <= smallest && !has_folios {
        return Ok(None);
    }

    erase(&mut out, own, What::Text)?;
    let mut canvas = Canvas::new(target, &mut out, faces)?;
    let drawn = plans.iter().map(|plan| plan.draw(&mut canvas, scale, faces)).collect::<Result<Vec<_>, _>>()?;
    canvas.commit()?;
    let edit = |(plan, drawn): (Plan<'_>, Rect)| {
        let others = plan.item.folio.iter().flat_map(|folio| &folio.others).map(|other| other.row);
        let rows = std::iter::once(plan.item.paragraph.row).chain(others).collect();
        Ok(Edit { rows, kind: Kind::ListItem, erased: Vec::new(), own: plan.own, drawn, links: Vec::new(), place: place_of(&out, &drawn)? })
    };
    plans.into_iter().zip(drawn).map(edit).collect::<Result<Vec<_>, Error>>().map(Some)
}
