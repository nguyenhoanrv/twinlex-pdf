//! Headings that came out too small.
//!
//! BabelDOC lays a heading out in the box of its source, which is only as wide as the English text. The Vietnamese heading is longer, so
//! BabelDOC makes the font smaller (9 pt instead of 14) and leaves the free width of the column unused. Such a heading is drawn again in the
//! size, weight, serif style and color of the source, widened to the right up to the edge of the column or the first thing in the way. Where
//! it still does not fit, it gets a little smaller, then goes on lines below if there is room; else BabelDOC's version stays.

use mupdf::pdf::PdfDocument;
use mupdf::{Error, Point, Rect};

use super::{Edit, Kind, Page, Paragraph, SCALES, areas_of, face_of, is_special, obstacles};
use crate::drawing::erase::{What, erase};
use crate::drawing::page_text::dominant;
use crate::drawing::{Canvas, Face, Faces, PageText, Run, area_of, place_of, wrap};

/// A heading below this part of its source size is drawn again.
const SHRUNK: f32 = 0.9;
/// From line to line, as a part of the font size.
const LINE_HEIGHT: f32 = 1.2;
/// Paragraphs that start this close to the left edge of a heading are in its column. Points.
const SAME_COLUMN: f32 = 8.0;

/// What a heading needs to be drawn.
struct Heading {
    /// Where its source starts on the baseline.
    at: Point,
    size: f32,
    face: Face,
    color: [f32; 3],
    text: String,
}

/// `None` when the source is not one line of plain text.
fn heading_of(page: &Page<'_>, title: &Paragraph) -> Result<Option<Heading>, Error> {
    let spans = page.text.spans_in(&area_of(&page.page, &title.place)?);
    let text = title.translation.trim().to_owned();
    let (Some(main), Some(first)) = (dominant(&spans), spans.iter().min_by(|a, b| a.origin.x.total_cmp(&b.origin.x))) else {
        return Ok(None);
    };
    let is_one_line = spans.iter().all(|span| span.origin.y.round() == first.origin.y.round());
    if !is_one_line || text.is_empty() || spans.iter().any(is_special) {
        return Ok(None);
    }
    Ok(Some(Heading { at: first.origin, size: main.size, face: face_of(main), color: main.color, text }))
}

/// The font size and the lines for room up to `right` and `bottom`: one line, smaller where it must be; else several, as large as possible.
fn plan(heading: &Heading, faces: &Faces, right: f32, bottom: f32) -> Option<(f32, Vec<String>)> {
    let room = right - heading.at.x;
    let sizes = || SCALES.iter().map(|scale| heading.size * scale);
    let width = |text: &str, size| faces.width(heading.face, text, size);
    if let Some(size) = sizes().find(|&size| width(&heading.text, size) <= room) {
        return Some((size, vec![heading.text.clone()]));
    }
    sizes().find_map(|size| {
        let lines = wrap(&heading.text, |_| Some(room), |text| width(text, size))?;
        let low = heading.at.y + (lines.len() - 1) as f32 * LINE_HEIGHT * size + faces.below(heading.face, size);
        (low <= bottom).then_some((size, lines))
    })
}

/// The right edge of the column of `heading`: that of the widest paragraph that starts where it does, else as far from the edge of the page
/// as it is on the left.
fn column_end(page: &Page<'_>, heading: &Heading, title: &Paragraph, here: &[Paragraph]) -> Result<f32, Error> {
    let mut end: Option<f32> = None;
    for other in here.iter().filter(|other| other.row != title.row) {
        let area = area_of(&page.page, &other.place)?;
        if (area.x0 - heading.at.x).abs() <= SAME_COLUMN {
            end = Some(end.map_or(area.x1, |end| end.max(area.x1)));
        }
    }
    let whole = page.page.bounds()?;
    Ok(end.unwrap_or(whole.x1 - (heading.at.x - whole.x0)))
}

/// Draws `title` again on the one page of `target`. `None` when it stays.
pub(super) fn redraw(page: &Page<'_>, target: &mut PdfDocument, title: &Paragraph, here: &[Paragraph]) -> Result<Option<Edit>, Error> {
    let Some(heading) = heading_of(page, title)? else { return Ok(None) };
    let mut out = target.load_pdf_page(0)?;
    let own = areas_of(&out, &title.drawn)?;
    let text = PageText::read(&out)?;
    let drawn: Vec<_> = own.iter().flat_map(|area| text.spans_in(area)).collect();
    let (face, faces) = (heading.face, page.faces);
    if dominant(&drawn).is_none_or(|drawn| drawn.size >= SHRUNK * heading.size) || !faces.can_show(face, &heading.text) {
        return Ok(None);
    }

    let (left, top, low) =
        (heading.at.x, heading.at.y - faces.above(face, heading.size), heading.at.y + faces.below(face, heading.size));
    let others = obstacles(&out, &text, &own)?;
    let on_line = others.iter().filter(|other| other.y1 > top && other.y0 < low && other.x0 > left + 1.0).map(|other| other.x0 - 2.0);
    let right = on_line.fold(column_end(page, &heading, title, here)?, f32::min);
    let under = others.iter().filter(|other| other.y0 >= low - 0.5 && other.x1 > left && other.x0 < right).map(|other| other.y0 - 1.0);
    let bottom = under.fold(out.bounds()?.y1, f32::min);
    let Some((size, lines)) = plan(&heading, faces, right, bottom) else { return Ok(None) };

    erase(&mut out, own.iter().copied(), What::Text)?;
    let mut canvas = Canvas::new(target, &mut out, faces)?;
    for (n, line) in lines.iter().enumerate() {
        let at = Point::new(left, heading.at.y + n as f32 * LINE_HEIGHT * size);
        canvas.text(&Run::new(line, at, size, face, heading.color))?;
    }
    canvas.commit()?;
    let width = lines.iter().map(|line| faces.width(face, line, size)).fold(0.0, f32::max);
    let last = heading.at.y + (lines.len() - 1) as f32 * LINE_HEIGHT * size;
    let drawn = Rect::new(left, heading.at.y - faces.above(face, size), left + width, last + faces.below(face, size));
    let place = place_of(&out, &drawn)?;
    Ok(Some(Edit { rows: vec![title.row], kind: Kind::Heading, erased: own.clone(), own, drawn, links: Vec::new(), place }))
}
