//! Filled shapes and lines on a mask, and finding long strokes in one.
//!
//! [`long_strokes`] follows `HoughLinesP` of OpenCV (Apache License 2.0, Copyright (C) 2000-2008 Intel Corporation and others), including
//! the order in which its random numbers visit the marks, so that it finds the same lines.

use super::{Plane, Raster};

type Point = (i64, i64);

/// The pixels of a line from `a` to `b`, both included (`LINE_8`).
fn walk((mut x, mut y): Point, b: Point, mut visit: impl FnMut(i64, i64)) {
    let (dx, dy) = ((b.0 - x).abs(), -(b.1 - y).abs());
    let (sx, sy) = (if x < b.0 { 1 } else { -1 }, if y < b.1 { 1 } else { -1 });
    let mut error = dx + dy;
    loop {
        visit(x, y);
        if (x, y) == b {
            return;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x += sx;
        }
        if twice <= dx {
            error += dx;
            y += sy;
        }
    }
}

/// The pixels of each row of a convex shape, its outline included, as (row, first, last).
pub fn convex_rows(corners: &[Point]) -> Vec<(i64, i64, i64)> {
    let Some(top) = corners.iter().map(|p| p.1).min() else { return Vec::new() };
    let bottom = corners.iter().map(|p| p.1).max().unwrap_or(top);
    let mut rows: Vec<(i64, i64, i64)> = (top..=bottom).map(|y| (y, i64::MAX, i64::MIN)).collect();
    for (n, a) in corners.iter().enumerate() {
        walk(*a, corners[(n + 1) % corners.len()], |x, y| {
            let row = &mut rows[(y - top) as usize];
            *row = (y, row.1.min(x), row.2.max(x));
        });
    }
    rows
}

/// `fillConvexPoly`.
pub fn fill_convex(mask: &mut Plane<u8>, corners: &[Point], value: u8) {
    let (w, h) = (mask.width as i64, mask.height as i64);
    for (y, first, last) in convex_rows(corners) {
        if (0..h).contains(&y) && last >= 0 && first < w {
            mask.row_mut(y as usize)[first.max(0) as usize..=last.min(w - 1) as usize].fill(value);
        }
    }
}

/// `line` of an odd `thickness`, with its round ends.
pub fn thick_line(mask: &mut Plane<u8>, a: Point, b: Point, thickness: usize, value: u8) {
    let half = thickness as f64 / 2.0;
    let radius = (half + 0.5) as i64;
    let (w, h) = (mask.width as i64, mask.height as i64);
    let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    let length = dx.hypot(dy);
    for y in (a.1.min(b.1) - radius).max(0)..=(a.1.max(b.1) + radius).min(h - 1) {
        for x in (a.0.min(b.0) - radius).max(0)..=(a.0.max(b.0) + radius).min(w - 1) {
            let (px, py) = ((x - a.0) as f64, (y - a.1) as f64);
            let end = |p: Point| (x - p.0).pow(2) + (y - p.1).pow(2) <= radius * radius;
            let along = px * dx + py * dy;
            let body = length > 0.0 && (0.0..=length * length).contains(&along) && (px * dy - py * dx).abs() <= (half + 0.5) * length;
            if body || end(a) || end(b) {
                mask.data[(y * w + x) as usize] = value;
            }
        }
    }
}

/// `HoughLinesP` with a distance step of 1 and `angles` steps in half a turn: straight strokes of at least `shortest` pixels, whose blanks
/// are at most `gap` wide.
pub fn long_strokes(marks: &Plane<bool>, angles: usize, threshold: i32, shortest: i64, gap: i64) -> Vec<(Point, Point)> {
    const SHIFT: u32 = 16;
    let (w, h) = (marks.width as i64, marks.height as i64);
    let distances = ((w + h) * 2 + 1) as usize;
    let middle = (distances as i64 - 1) / 2;
    let turns: Vec<(f32, f32)> = (0..angles)
        .map(|n| (n as f64 * std::f64::consts::PI / angles as f64).sin_cos())
        .map(|(sin, cos)| (cos as f32, sin as f32))
        .collect();
    let mut votes = vec![0i32; angles * distances];
    let slot = |n: usize, x: i64, y: i64| {
        let (cos, sin) = turns[n];
        n * distances + ((x as f32 * cos + y as f32 * sin).round_ties_even() as i64 + middle) as usize
    };
    let mut left: Plane<bool> = Raster::clone(marks);
    let mut points: Vec<Point> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| marks.data[(y * w + x) as usize]).collect();
    let mut random = u64::MAX;
    let mut out = Vec::new();
    while !points.is_empty() {
        random = (random & 0xFFFF_FFFF) * 4_164_903_690 + (random >> 32);
        let (x, y) = points.swap_remove((random as u32 % points.len() as u32) as usize);
        if !left.data[(y * w + x) as usize] {
            continue;
        }
        let (mut most, mut best) = (threshold - 1, 0);
        for n in 0..angles {
            let count = &mut votes[slot(n, x, y)];
            *count += 1;
            if *count > most {
                (most, best) = (*count, n);
            }
        }
        if most < threshold {
            continue;
        }
        let (a, b) = (-f64::from(turns[best].1), f64::from(turns[best].0));
        let flat = a.abs() > b.abs();
        let (one, half) = (f64::from(1 << SHIFT), 1i64 << (SHIFT - 1));
        let (start, step) = if flat {
            ((x, (y << SHIFT) + half), (if a > 0.0 { 1 } else { -1 }, (b * one / a.abs()).round_ties_even() as i64))
        } else {
            (((x << SHIFT) + half, y), ((a * one / b.abs()).round_ties_even() as i64, if b > 0.0 { 1 } else { -1 }))
        };
        // the pixels from the start on in one of the two directions, as far as the picture goes
        let trail = |sign: i64| {
            (0..)
                .map(move |n| (start.0 + sign * n * step.0, start.1 + sign * n * step.1))
                .map(move |(x, y)| if flat { (x, y >> SHIFT) } else { (x >> SHIFT, y) })
                .take_while(move |(x, y)| (0..w).contains(x) && (0..h).contains(y))
        };
        let ends = [1, -1].map(|sign| {
            let (mut end, mut blanks) = ((x, y), 0);
            for (x, y) in trail(sign) {
                if left.data[(y * w + x) as usize] {
                    (end, blanks) = ((x, y), 0);
                } else {
                    blanks += 1;
                    if blanks > gap {
                        break;
                    }
                }
            }
            end
        });
        let long = (ends[1].0 - ends[0].0).abs() >= shortest || (ends[1].1 - ends[0].1).abs() >= shortest;
        for (sign, end) in [1, -1].into_iter().zip(ends) {
            for (x, y) in trail(sign) {
                if left.data[(y * w + x) as usize] {
                    if long {
                        (0..angles).for_each(|n| votes[slot(n, x, y)] -= 1);
                    }
                    left.data[(y * w + x) as usize] = false;
                }
                if (x, y) == end {
                    break;
                }
            }
        }
        if long {
            out.push((ends[0], ends[1]));
        }
    }
    out
}
