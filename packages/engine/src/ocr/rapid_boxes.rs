//! From the answer of the detection model to the corners of text lines, as RapidOCR 3.10 does it (Apache License 2.0, RapidAI and
//! PaddlePaddle authors). Its roundings are kept: they decide what the recognition model gets to see.

use super::Corners;
use crate::picture::shape::{outlines, smallest_box};
use crate::picture::{Plane, draw, filter};

const MARK: f32 = 0.3;
const MIN_SCORE: f64 = 0.5;
const MOST: usize = 1000;
const MIN_SIDE: f32 = 3.0;
/// Lines whose tops are less than this apart are in one row.
const ROW: f64 = 10.0;

/// The lines in `answer`, which has for each of its pixels how surely it is text, as corners in a picture of `width` x `height`. `unclip`
/// is how far the boxes are widened: the model marks a narrower strip than the text.
pub fn lines(answer: &Plane<f32>, width: usize, height: usize, unclip: f64) -> Vec<Corners> {
    let marks = filter::dilate(&answer.map(|v| u8::from(v > MARK)), 2).map(|v| v != 0);
    let mut found = Vec::new();
    for outline in outlines(&marks, MOST) {
        let Some((corners, side)) = smallest_box(&outline) else { continue };
        let corners = corners.map(|(x, y)| (f64::from(x), f64::from(y)));
        if side < MIN_SIDE || score(answer, &corners) < MIN_SCORE {
            continue;
        }
        let Some((corners, side)) = smallest_box(&widened(&corners, unclip)) else { continue };
        if side < MIN_SIDE + 2.0 {
            continue;
        }
        let scaled = |v: f32, from: usize, to: usize| f64::from((v / from as f32 * to as f32).round_ties_even()).clamp(0.0, to as f64);
        let corners = corners.map(|(x, y)| (scaled(x, answer.width, width), scaled(y, answer.height, height)));
        let corners = in_order(corners).map(|(x, y)| (x.min(width as f64 - 1.0), y.min(height as f64 - 1.0)));
        if length(corners[0], corners[1]) as i64 > 3 && length(corners[0], corners[3]) as i64 > 3 {
            found.push(corners);
        }
    }
    sort(&mut found);
    found
}

pub fn length(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The mean answer inside a box.
fn score(answer: &Plane<f32>, corners: &Corners) -> f64 {
    let [left, top, ..] = super::around(corners).map(|v| v.floor().max(0.0));
    let inside = corners.map(|(x, y)| ((x - left) as i64, (y - top) as i64));
    let (mut sum, mut count) = (0.0, 0u32);
    for (y, first, last) in draw::convex_rows(&inside) {
        let y = y + top as i64;
        if !(0..answer.height as i64).contains(&y) {
            continue;
        }
        let row = answer.row(y as usize);
        for x in (first + left as i64).max(0)..=(last + left as i64).min(answer.width as i64 - 1) {
            sum += f64::from(row[x as usize]);
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum / f64::from(count) }
}

/// The box pushed outwards on all sides with round corners, as the Clipper library offsets a polygon of whole numbers.
fn widened(corners: &Corners, ratio: f64) -> Vec<(i64, i64)> {
    let next = |n: usize| corners[(n + 1) % 4];
    let doubled: f64 = (0..4).map(|n| corners[n].0 * next(n).1 - next(n).0 * corners[n].1).sum();
    let around: f64 = (0..4).map(|n| length(corners[n], next(n))).sum();
    let by = doubled.abs() / 2.0 * ratio / around;
    let mut whole = corners.map(|(x, y)| (x.trunc(), y.trunc()));
    let doubled: f64 = (0..4).map(|n| whole[n].0 * whole[(n + 1) % 4].1 - whole[(n + 1) % 4].0 * whole[n].1).sum();
    if doubled < 0.0 {
        whole.reverse();
    }
    let outward = |n: usize| {
        let (a, b) = (whole[n], whole[(n + 1) % 4]);
        let size = length(a, b);
        if size == 0.0 { (0.0, 0.0) } else { ((b.1 - a.1) / size, -(b.0 - a.0) / size) }
    };
    let bend = (by * 0.25).min(0.25); // how far the arc's chords may stay inside it
    let steps = (std::f64::consts::PI / (1.0 - bend / by).acos()).min(by * std::f64::consts::PI);
    let (sin, cos) = (std::f64::consts::TAU / steps).sin_cos();
    let mut out = Vec::new();
    let mut push = |at: (f64, f64), (nx, ny): (f64, f64)| out.push(((at.0 + nx * by).round() as i64, (at.1 + ny * by).round() as i64));
    for (n, corner) in whole.iter().enumerate() {
        let (before, after) = (outward((n + 3) % 4), outward(n));
        let (sine, cosine) = (before.0 * after.1 - after.0 * before.1, before.0 * after.0 + before.1 * after.1);
        if (sine * by).abs() < 1.0 && cosine > 0.0 {
            push(*corner, before);
            continue;
        }
        let turns = (steps / std::f64::consts::TAU * sine.atan2(cosine).abs()).round().max(1.0) as usize;
        let mut normal = before;
        for _ in 0..turns {
            push(*corner, normal);
            normal = (normal.0 * cos - sin * normal.1, normal.0 * sin + normal.1 * cos);
        }
        push(*corner, after);
    }
    out
}

/// Top left, top right, bottom right, bottom left: the two leftmost corners are the left ones.
fn in_order(mut corners: Corners) -> Corners {
    corners.sort_by(|a, b| a.0.total_cmp(&b.0));
    let [a, b, c, d] = corners;
    let (top_left, bottom_left) = if b.1 < a.1 { (b, a) } else { (a, b) };
    let (top_right, bottom_right) = if d.1 < c.1 { (d, c) } else { (c, d) };
    [top_left, top_right, bottom_right, bottom_left]
}

/// By row, and within a row from left to right.
fn sort(lines: &mut [Corners]) {
    lines.sort_by(|a, b| a[0].1.total_cmp(&b[0].1));
    for row in lines.chunk_by_mut(|a, b| b[0].1 - a[0].1 < ROW) {
        row.sort_by(|a, b| a[0].0.total_cmp(&b[0].0));
    }
}
