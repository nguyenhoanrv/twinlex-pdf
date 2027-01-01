//! Finds leader dots that are drawings: many small round dots, or one dashed line.

use mupdf::drawing::{Drawing, DrawingItem};
use mupdf::{Point, Rect};

use super::cells::Cell;
use super::median;

/// Dots closer together than this are no dots, and a row of them could be endless. Points.
const MIN_PITCH: f32 = 0.2;

fn width(rect: &Rect) -> f32 {
    rect.x1 - rect.x0
}

fn height(rect: &Rect) -> f32 {
    rect.y1 - rect.y0
}

fn center(item: &DrawingItem) -> Option<f32> {
    let of = |points: &[Point]| {
        let (least, most) = points.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), point| (a.min(point.x), b.max(point.x)));
        (least + most) / 2.0
    };
    match item {
        DrawingItem::Curve(a, b, c, d) => Some(of(&[*a, *b, *c, *d])),
        DrawingItem::Rect { rect, .. } => Some((rect.x0 + rect.x1) / 2.0),
        DrawingItem::Quad(quad) => Some(of(&[quad.ul, quad.ur, quad.ll, quad.lr])),
        DrawingItem::Line(..) => None,
    }
}

/// Where the dots of a drawing are, and their radius: one drawing may hold a whole row of dots.
fn dots(drawing: &Drawing) -> (Vec<f32>, f32) {
    let area = &drawing.rect;
    if width(area) <= 1.5 * height(area) + 1e-3 && width(area) <= 4.0 {
        return (vec![(area.x0 + area.x1) / 2.0], width(area).min(height(area)) / 2.0);
    }
    let mut centers: Vec<f32> = drawing.items.iter().filter_map(center).collect();
    centers.sort_by(f32::total_cmp);
    // the curves of one dot lie close together
    let dots = centers.chunk_by(|a, b| b - a <= height(area).max(0.3)).map(|dot| dot.iter().sum::<f32>() / dot.len() as f32);
    (dots.collect(), height(area) / 2.0)
}

/// The leader drawn between `title`, the last line of an entry, and `page`, its page number.
pub(super) fn drawn_leader(drawings: &[Drawing], title: &Cell, page: &Cell) -> Option<Cell> {
    let (top, bottom) = (title.base - 0.5 * title.size, title.base + 0.3 * title.size);
    let is_between = |drawing: &&Drawing| {
        let area = &drawing.rect;
        area.y0 >= top - 0.5
            && area.y1 <= bottom + 0.5
            && area.x0 >= title.bounds.x1 - 0.5
            && area.x1 <= page.bounds.x0 + 0.5
            && height(area) <= 0.5 * title.size + 0.5
    };
    let found: Vec<&Drawing> = drawings.iter().filter(is_between).collect();
    let dashes = |drawing: &Drawing| drawing.dashes.as_ref().map(|dashes| dashes.dashes.iter().sum::<f32>()).filter(|sum| *sum > MIN_PITCH);
    let mut long = found.iter().filter(|drawing| width(&drawing.rect) >= 2.0 * title.size);
    let dashed = long.find_map(|drawing| Some((*drawing, dashes(drawing)?)));
    let (used, pitch, radius) = if let Some((line, pitch)) = dashed {
        (vec![line], pitch, line.width.filter(|width| *width > 0.0).unwrap_or(1.0) / 2.0)
    } else {
        let used: Vec<&Drawing> = found.into_iter().filter(|drawing| drawing.fill.is_some() || drawing.color.is_some()).collect();
        let (mut centers, mut radii) = (Vec::new(), Vec::new());
        for drawing in &used {
            let (found, radius) = dots(drawing);
            radii.extend(found.iter().map(|_| radius));
            centers.extend(found);
        }
        centers.sort_by(f32::total_cmp);
        let mut steps: Vec<f32> = centers.windows(2).map(|pair| pair[1] - pair[0]).filter(|step| *step > MIN_PITCH).collect();
        steps.sort_by(f32::total_cmp);
        if centers.len() < 4 {
            return None;
        }
        (used, *steps.get(steps.len() / 2)?, median(radii)?)
    };
    let area = used.iter().map(|drawing| drawing.rect).reduce(|a, b| a.union(&b))?;
    let color = used[0].fill.or(used[0].color).unwrap_or_default();
    (pitch > 0.0 && radius > 0.0 && width(&area) >= 2.0 * title.size).then(|| Cell::drawn_leader(area, pitch, radius, color, title))
}
