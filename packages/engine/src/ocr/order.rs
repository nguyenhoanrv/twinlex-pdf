//! The order in which the lines of a scanned page are read.

use super::Bounds;

/// Cuts the page at its widest gap, across or down, and reads the upper part before the lower and the left before the right, again and
/// again. Lines come from the engine by height over the whole page, and paragraphs are built in the order of the text: two columns read in
/// turns would make a paragraph of each line.
///
/// Between two columns with level lines there are gaps across too, but narrower than the one between the columns. Line boxes are taller
/// than the text and often touch, so a fifth of their height is taken off above and below when looking for gaps across.
pub fn reading_order(boxes: &[Bounds]) -> Vec<usize> {
    let mut out = Vec::with_capacity(boxes.len());
    split(boxes, (0..boxes.len()).collect(), &mut out);
    out
}

fn split(boxes: &[Bounds], lines: Vec<usize>, out: &mut Vec<usize>) {
    // parts still to read, the next one last: a page of many lines must not nest as many calls
    let mut waiting = vec![lines];
    while let Some(mut lines) = waiting.pop() {
        let down = |n: &usize| {
            let [_, top, _, bottom] = boxes[*n];
            let less = 0.2 * (bottom - top);
            (top + less, bottom - less)
        };
        let across = |n: &usize| (boxes[*n][0], boxes[*n][2]);
        let (rows, columns) = (widest_gap(lines.iter().map(down)), widest_gap(lines.iter().map(across)));
        // of two gaps alike, the one further on; of two the same, the one across
        let by_row = rows.0.total_cmp(&columns.0).then(rows.1.total_cmp(&columns.1)).is_ge();
        let (width, cut) = if by_row { rows } else { columns };
        if width > 0.0 {
            let before = |n: &usize| {
                let (low, high) = if by_row { down(n) } else { across(n) };
                (low + high) / 2.0 < cut
            };
            let (first, second): (Vec<usize>, Vec<usize>) = lines.into_iter().partition(before);
            waiting.push(second);
            waiting.push(first);
        } else {
            lines.sort_by(|a, b| boxes[*a][1].total_cmp(&boxes[*b][1]).then(boxes[*a][0].total_cmp(&boxes[*b][0])));
            out.extend(lines);
        }
    }
}

/// How wide the widest gap between the spans is, and its middle; zeros without one.
fn widest_gap(spans: impl Iterator<Item = (f64, f64)>) -> (f64, f64) {
    let mut spans: Vec<(f64, f64)> = spans.collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut best = (0.0, 0.0);
    let mut end: Option<f64> = None;
    for (low, high) in spans {
        if let Some(end) = end.filter(|end| low - end > best.0) {
            best = (low - end, (end + low) / 2.0);
        }
        end = Some(end.map_or(high, |end| end.max(high)));
    }
    best
}
