//! Areas in a picture: areas of one colour, the thickness of strokes, the outlines of marks.

use super::{Picture, Plane, Raster};

/// A box of whole pixels: left, top, right, bottom, the last two excluded.
pub type Bounds = (usize, usize, usize, usize);

/// An area of one colour.
pub struct Area {
    pub mask: Plane<bool>,
    pub bounds: Bounds,
    pub pixels: usize,
}

/// `floodFill` with a fixed range and 4 neighbours: the area around `seed` whose channels differ from the seed's by at most `tolerance`.
pub fn flood(image: &Picture, seed: (usize, usize), tolerance: u8) -> Area {
    let (w, h) = (image.width, image.height);
    let start = image.pixel(seed.0, seed.1);
    let (low, high) = (start.map(|v| v.saturating_sub(tolerance)), start.map(|v| v.saturating_add(tolerance)));
    let close = |x: usize, y: usize| image.at(x, y).iter().zip(low.iter().zip(&high)).all(|(v, (low, high))| low <= v && v <= high);
    let open = |mask: &Plane<bool>, x: usize, y: usize| !mask.data[y * w + x] && close(x, y);
    let mut mask: Plane<bool> = Raster::new(w, h, 1);
    let mut bounds = (seed.0, seed.1, seed.0 + 1, seed.1 + 1);
    let mut pixels = 0;
    let mut waiting = vec![seed];
    while let Some((x, y)) = waiting.pop() {
        if mask.data[y * w + x] {
            continue;
        }
        let mut left = x;
        while left > 0 && open(&mask, left - 1, y) {
            left -= 1;
        }
        let mut right = x + 1;
        while right < w && open(&mask, right, y) {
            right += 1;
        }
        mask.row_mut(y)[left..right].fill(true);
        pixels += right - left;
        bounds = (bounds.0.min(left), bounds.1.min(y), bounds.2.max(right), bounds.3.max(y + 1));
        for near in [y.checked_sub(1), (y + 1 < h).then_some(y + 1)].into_iter().flatten() {
            let mut inside = false;
            for x in left..right {
                let fits = open(&mask, x, near);
                if fits && !inside {
                    waiting.push((x, near));
                }
                inside = fits;
            }
        }
    }
    Area { mask, bounds, pixels }
}

/// `distanceTransform(DIST_L2, 5)`: how far each mark lies from the nearest blank, in two passes with the steps 1, 1.4 and 2.1969.
pub fn distance(marks: &Plane<bool>) -> Plane<f32> {
    const STEPS: [(i64, i64, i64); 8] = [
        (-1, -2, 143_976),
        (1, -2, 143_976),
        (-2, -1, 143_976),
        (-1, -1, 91_750),
        (0, -1, 65_536),
        (1, -1, 91_750),
        (2, -1, 143_976),
        (-1, 0, 65_536),
    ];
    let (w, h) = (marks.width as i64, marks.height as i64);
    let mut places: Vec<i64> = marks.data.iter().map(|m| if *m { i64::from(i32::MAX) } else { 0 }).collect();
    let mut pass = |sign: i64, n: i64| {
        let (x, y) = (n % w, n / w);
        let mut best = places[n as usize];
        if best == 0 {
            return;
        }
        for (dx, dy, step) in STEPS {
            let (nx, ny) = (x + sign * dx, y + sign * dy);
            if (0..w).contains(&nx) && (0..h).contains(&ny) {
                best = best.min(places[(ny * w + nx) as usize] + step);
            }
        }
        places[n as usize] = best;
    };
    (0..w * h).for_each(|n| pass(1, n));
    (0..w * h).rev().for_each(|n| pass(-1, n));
    Raster::from_data(marks.width, marks.height, 1, places.into_iter().map(|v| v as f32 / 65_536.0).collect())
}

type Point = (i64, i64);

/// Collects the group of touching pixels of one kind (marks touch at corners too, blanks only at sides) from the places in `waiting`.
/// Returns its outline: for marks their own edge pixels, for blanks the marks around them.
fn group(marks: &Plane<bool>, seen: &mut [bool], waiting: &mut Vec<Point>, kind: bool) -> Vec<Point> {
    const AROUND: [Point; 8] = [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)];
    let (w, h) = (marks.width as i64, marks.height as i64);
    let mut outline = Vec::new();
    while let Some((x, y)) = waiting.pop() {
        let mut edge = false;
        for (dx, dy) in &AROUND[..if kind { 8 } else { 4 }] {
            let (nx, ny) = (x + dx, y + dy);
            if !(0..w).contains(&nx) || !(0..h).contains(&ny) {
                edge = true;
                continue;
            }
            let near = (ny * w + nx) as usize;
            if marks.data[near] != kind {
                edge = true;
                if !kind {
                    outline.push((nx, ny));
                }
            } else if !seen[near] {
                seen[near] = true;
                waiting.push((nx, ny));
            }
        }
        if kind && edge {
            outline.push((x, y));
        }
    }
    outline
}

/// The outlines `findContours(RETR_LIST)` finds: of every group of touching marks, and of every hole in one. The last found comes first,
/// and only the first `most` are returned.
pub fn outlines(marks: &Plane<bool>, most: usize) -> Vec<Vec<Point>> {
    let (w, h) = (marks.width as i64, marks.height as i64);
    let mut seen = vec![false; marks.data.len()];
    let mut waiting = Vec::new();
    // the blanks that reach the border are the ground, not a hole
    let border = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]));
    for (x, y) in border {
        let place = (y * w + x) as usize;
        if !marks.data[place] && !seen[place] {
            seen[place] = true;
            waiting.push((x, y));
        }
    }
    group(marks, &mut seen, &mut waiting, false);
    let mut found = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let place = (y * w + x) as usize;
            if !seen[place] {
                seen[place] = true;
                waiting.push((x, y));
                found.push(group(marks, &mut seen, &mut waiting, marks.data[place]));
            }
        }
    }
    found.reverse();
    found.truncate(most);
    found
}

/// The corners of the convex hull, in order around it.
fn hull(points: &[Point]) -> Vec<(f64, f64)> {
    let mut points = points.to_vec();
    points.sort_unstable();
    points.dedup();
    let turn = |a: Point, b: Point, c: Point| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let half = |points: &mut dyn Iterator<Item = Point>| {
        let mut out: Vec<Point> = Vec::new();
        for p in points {
            while out.len() >= 2 && turn(out[out.len() - 2], out[out.len() - 1], p) <= 0 {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut out = half(&mut points.iter().copied());
    out.extend(half(&mut points.iter().rev().copied()));
    out.into_iter().map(|(x, y)| (x as f64, y as f64)).collect()
}

/// `a * b + c * d` with the roundings of OpenCV's builds: the one for ARM rounds once less.
fn sum_of_products(a: f32, b: f32, c: f32, d: f32) -> f32 {
    if cfg!(target_arch = "aarch64") { a.mul_add(b, c * d) } else { a * b + c * d }
}

/// `minAreaRect` and `boxPoints`: the corners of the smallest rectangle around some points, and its shorter side. `None` for points on a
/// line, around which there is no area.
///
/// The text recognition cuts these corners off to whole pixels, where the rounding errors of OpenCV's 32-bit arithmetic count (275.9999
/// is another pixel than 276): its steps are kept one by one.
pub fn smallest_box(points: &[Point]) -> Option<([(f32, f32); 4], f32)> {
    let mut hull = hull(points);
    let n = hull.len();
    if n < 3 {
        return None;
    }
    // it starts after the top left corner, where the outline starts
    let first = (0..n).min_by(|a, b| hull[*a].1.total_cmp(&hull[*b].1).then(hull[*a].0.total_cmp(&hull[*b].0)))?;
    hull.rotate_left((first + 1) % n);
    let hull: Vec<(f32, f32)> = hull.into_iter().map(|(x, y)| (x as f32, y as f32)).collect();
    let sides: Vec<(f32, f32)> = (0..n).map(|i| (hull[(i + 1) % n].0 - hull[i].0, hull[(i + 1) % n].1 - hull[i].1)).collect();
    let unit = |i: usize| {
        let (x, y) = (f64::from(sides[i].0), f64::from(sides[i].1));
        let by = (1.0 / (x * x + y * y).sqrt()) as f32;
        (sides[i].0 * by, sides[i].1 * by)
    };
    // the corners touched by the lower, right, upper and left side of a rectangle that turns around the hull
    let lowest = |value: &dyn Fn(usize) -> f32| (1..n).fold(0, |best, i| if value(i) < value(best) { i } else { best });
    let mut touched = [lowest(&|i| hull[i].1), lowest(&|i| -hull[i].0), lowest(&|i| -hull[i].1), lowest(&|i| hull[i].0)];
    let mut best: Option<(f32, [f32; 4], [usize; 2])> = None;
    for _ in 0..n {
        let turned = |side: usize, (x, y): (f32, f32)| [(x, y), (y, -x), (-x, -y), (-y, x)][side];
        let ahead: [(f32, f32); 4] = std::array::from_fn(|side| turned(side, sides[touched[side]]));
        let nearer = |a: (f32, f32), b: (f32, f32)| sum_of_products(a.1, b.0, -a.0, b.1) < 0.0;
        let side = (1..4).fold(0, |best, side| if nearer(ahead[side], ahead[best]) { side } else { best });
        let (a, b) = turned(side, unit(touched[side]));
        touched[side] = (touched[side] + 1) % n;
        let between = |to: usize, from: usize| (hull[touched[to]].0 - hull[touched[from]].0, hull[touched[to]].1 - hull[touched[from]].1);
        let ((dx, dy), (ex, ey)) = (between(1, 3), between(2, 0));
        let (width, height) = (sum_of_products(dx, a, dy, b), sum_of_products(-ex, b, ey, a));
        if best.is_none_or(|(least, ..)| width * height <= least) {
            best = Some((width * height, [a, b, width, height], [touched[3], touched[0]]));
        }
    }
    let (_, [a, b, width, height], [left, bottom]) = best?;
    let c1 = sum_of_products(a, hull[left].0, hull[left].1, b);
    let c2 = sum_of_products(-b, hull[bottom].0, hull[bottom].1, a);
    let scale = 1.0 / sum_of_products(a, a, b, b);
    let corner = (sum_of_products(c1, a, -c2, b) * scale, sum_of_products(a, c2, b, c1) * scale);
    let (across, up) = ((a * width, b * width), (-b * height, a * height));
    let middle = (sum_of_products(across.0 + up.0, 0.5, corner.0, 1.0), sum_of_products(across.1 + up.1, 0.5, corner.1, 1.0));
    let length = |(x, y): (f32, f32)| (f64::from(x) * f64::from(x) + f64::from(y) * f64::from(y)).sqrt() as f32;
    let (mut wide, mut high, mut angle) = (length(up), length(across), -std::f64::consts::FRAC_PI_2);
    if across.0 == 0.0 && across.1 > 0.0 {
        std::mem::swap(&mut wide, &mut high);
    } else {
        angle = -f64::from(across.0).atan2(f64::from(across.1));
    }
    let degrees = (angle * 180.0 / std::f64::consts::PI) as f32;
    let (sin, cos) = (f64::from(degrees) * std::f64::consts::PI / 180.0).sin_cos();
    let (sin, cos) = (sin as f32 * 0.5, cos as f32 * 0.5);
    let (ah, aw, bh, bw) = (sin * high, sin * wide, cos * high, cos * wide);
    let corners = [
        (middle.0 - ah - bw, middle.1 + bh - aw),
        (middle.0 + ah - bw, middle.1 - bh - aw),
        (middle.0 + ah + bw, middle.1 - bh + aw),
        (middle.0 - ah + bw, middle.1 + bh + aw),
    ];
    Some((corners, wide.min(high)))
}

/// `boundingRect` of the pixels that are not 0.
pub fn bounds(marks: &Plane<u8>) -> Option<Bounds> {
    let mut out: Option<Bounds> = None;
    for y in 0..marks.height {
        let row = marks.row(y);
        let Some(first) = row.iter().position(|v| *v != 0) else { continue };
        let last = row.iter().rposition(|v| *v != 0).unwrap_or(first) + 1;
        out = Some(out.map_or((first, y, last, y + 1), |b| (b.0.min(first), b.1, b.2.max(last), y + 1)));
    }
    out
}
