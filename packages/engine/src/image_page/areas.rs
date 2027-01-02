//! The flat areas of a page's picture that hold its text: cards, buttons, table cells, the page itself.

use super::ink::{self, Color, Pixels};
use crate::ocr::Bounds;
use crate::picture::{Picture, Plane, filter, median, median_color, shape};

pub struct Area {
    pub id: usize,
    pub bounds: Pixels,
    pub color: Color,
    pub is_page: bool,
    /// Where the colour of the area is; `None` for a ground that is not flat (a photo, a gradient), whose box is the whole page.
    pub flat: Option<Plane<bool>>,
}

/// Finds the area of each line by filling from points beside its text.
pub struct Areas<'a> {
    image: &'a Picture,
    /// The picture to fill in: a noisy one is blurred first.
    smooth: Option<Picture>,
    tolerance: u8,
    pub found: Vec<Area>,
}

impl<'a> Areas<'a> {
    pub fn new(image: &'a Picture) -> Self {
        let gray = image.gray();
        let quiet = filter::median3(&gray);
        let noise = median(&mut gray.data.iter().zip(&quiet.data).map(|(a, b)| f64::from(a.abs_diff(*b))).collect::<Vec<_>>());
        let smooth = (noise > 0.6).then(|| filter::blur(image, 1.2));
        Self { image, smooth, tolerance: (5.0 + 6.0 * noise).clamp(5.0, 16.0) as u8, found: Vec::new() }
    }

    /// Points to fill from, those closest to the colour of the ground first. That colour is the one most pixels in the line's box share:
    /// true even when a button fits its text so closely that the frame around the box lies outside it.
    fn seeds(&self, bounds: &Bounds) -> Vec<(usize, usize)> {
        let (w, h) = (self.image.width, self.image.height);
        let [x0, y0, x1, y1] = *bounds;
        let (left, top) = ((x0 as i64).max(0) as usize, (y0 as i64).max(0) as usize);
        let (right, bottom) = (((x1 as i64 + 1).max(0) as usize).min(w), ((y1 as i64 + 1).max(0) as usize).min(h));
        let mut groups = vec![(0u32, [0u64; 3]); 1 << 15];
        for y in top..bottom {
            for x in left..right {
                let p = self.image.pixel(x, y);
                let group = &mut groups[p.iter().fold(0, |key, v| key * 32 + usize::from(v >> 3))];
                group.0 += 1;
                group.1.iter_mut().zip(p).for_each(|(sum, v)| *sum += u64::from(v));
            }
        }
        // of groups alike, the first
        let (count, sums) = groups.iter().rev().max_by_key(|group| group.0).copied().unwrap_or_default();
        let ground = if count == 0 { [255.0; 3] } else { sums.map(|sum| sum as f64 / f64::from(count)) };
        let (cx, cy, height) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, y1 - y0);
        let (left, top, right, bottom) = (x0 + 2.0, y0 + 2.0, x1 - 2.0, y1 - 2.0);
        let mut points = vec![(left, top), (right, top), (left, bottom), (right, bottom), (cx, top), (cx, bottom)];
        for away in [(0.1 * height).max(2.0), (0.3 * height).max(4.0)] {
            points.extend([(x0 - away, cy), (x1 + away, cy), (cx, y0 - away), (cx, y1 + away)]);
        }
        let on_page = |(x, y): &(f64, f64)| (0.0..w as f64).contains(x) && (0.0..h as f64).contains(y);
        // the filling compares with the colour of its first pixel: not one of JPEG's noisy ones
        let closest = |(x, y): (f64, f64)| {
            let (x, y) = (x as usize, y as usize);
            let near = (y.saturating_sub(2)..(y + 3).min(h)).flat_map(|y| (x.saturating_sub(2)..(x + 3).min(w)).map(move |x| (x, y)));
            let away = |(x, y): (usize, usize)| self.image.pixel(x, y).iter().zip(ground).map(|(v, g)| (f64::from(*v) - g).powi(2)).sum::<f64>().sqrt();
            near.map(|at| (away(at), at)).min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let mut best: Vec<(f64, (usize, usize))> = points.into_iter().filter(on_page).filter_map(closest).collect();
        best.sort_by(|a, b| a.0.total_cmp(&b.0));
        let limit = f64::from(self.tolerance) * 2.0;
        if best.first().is_some_and(|(away, _)| *away <= limit.max(10.0)) {
            best.retain(|(away, _)| *away <= limit.max(10.0));
        }
        best.into_iter().map(|(_, at)| at).collect()
    }

    /// The index in `found` of the area around a line.
    pub fn of(&mut self, bounds: &Bounds) -> usize {
        let seeds = self.seeds(bounds);
        let Some(seed) = seeds.first().copied() else { return self.uneven(bounds) };
        let known = |(x, y): &(usize, usize)| self.found.iter().position(|area| area.flat.as_ref().is_some_and(|flat| flat.data[y * flat.width + x]));
        if let Some(known) = seeds.iter().take(3).find_map(known) {
            return known;
        }
        let filled = shape::flood(self.smooth.as_ref().unwrap_or(self.image), seed, self.tolerance);
        let (left, top, right, bottom) = filled.bounds;
        let reach = [left, top, right, bottom].map(|v| v as f64);
        let size = ((bounds[2] - bounds[0]) * (bounds[3] - bounds[1])).max(1.0);
        // it must go around the line, whose text makes holes in it: a button around its text may be no larger than the line
        let encloses = reach[0] <= bounds[0] + 2.0 && reach[2] >= bounds[2] - 2.0 && reach[1] <= bounds[1] + 2.0 && reach[3] >= bounds[3] - 2.0;
        if (filled.pixels as f64) < 0.5 * size || !encloses {
            return self.uneven(bounds);
        }
        let (w, h) = (self.image.width, self.image.height);
        let (image, (x, y)) = (self.image, seed);
        let near = (y.saturating_sub(2)..(y + 3).min(h)).flat_map(|y| (x.saturating_sub(2)..(x + 3).min(w)).map(move |x| image.at(x, y)));
        let color = median_color(near).map_or([255; 3], ink::to_color);
        let is_page = reach[2] - reach[0] >= 0.9 * w as f64 && reach[3] - reach[1] >= 0.9 * h as f64;
        self.add([left, top, right, bottom].map(|v| v as i64), color, is_page, Some(filled.mask))
    }

    fn uneven(&mut self, bounds: &Bounds) -> usize {
        if let Some(known) = self.found.iter().position(|area| area.flat.is_none()) {
            return known;
        }
        let color = ink::around(self.image, bounds, 4).unwrap_or([255; 3]);
        self.add([0, 0, self.image.width as i64, self.image.height as i64], color, true, None)
    }

    fn add(&mut self, bounds: Pixels, color: Color, is_page: bool, flat: Option<Plane<bool>>) -> usize {
        let id = self.found.len();
        self.found.push(Area { id, bounds, color, is_page, flat });
        id
    }
}

/// The largest box around `bounds` in which the ground of the area goes on; other texts end it. Two pixels in a hundred may be noise.
pub fn room(area: &Area, bounds: Pixels, pad: i64) -> Pixels {
    let Some(flat) = &area.flat else { return bounds };
    let (w, h) = (flat.width as i64, flat.height as i64);
    let [x0, y0, x1, y1] = bounds;
    let [ax0, ay0, ax1, ay1] = area.bounds;
    let (rows, columns) = (y0.max(0)..h.min(y1 + 1), x0.max(0)..w.min(x1 + 1));
    let is_free = |free: usize, all: usize| free as f64 / all.max(1) as f64 >= 0.98;
    let column = |x: i64| is_free(rows.clone().filter(|y| flat.data[(y * w + x) as usize]).count(), rows.clone().count());
    let row = |y: i64| is_free(columns.clone().filter(|x| flat.data[(y * w + x) as usize]).count(), columns.clone().count());
    let (right, left) = ((x1 + pad).min(w), (x0 - pad).max(0));
    let (below, above) = ((y1 + pad).min(h), (y0 - pad).max(0));
    let x1_free = if right < ax1.min(w) { (right..ax1.min(w)).find(|x| !column(*x)).unwrap_or(ax1.min(w)) } else { x1 };
    let x0_free = if left > ax0 { (ax0.max(0)..left).rev().find(|x| !column(*x)).map_or(ax0.max(0), |x| x + 1) } else { x0 };
    let y1_free = if below < ay1 { (below..ay1.min(h)).find(|y| !row(*y)).unwrap_or(ay1.min(h)) } else { y1 };
    let y0_free = if above > ay0 { (ay0.max(0)..above).rev().find(|y| !row(*y)).map_or(ay0.max(0), |y| y + 1) } else { y0 };
    [x0_free.min(x0), y0_free.min(y0), x1_free.max(x1), y1_free.max(y1)]
}

/// The areas in a grid: cells of a table, which touch at least two others that are in line with them. Between buttons there are gaps.
pub fn grid_cells(areas: &[Area]) -> Vec<usize> {
    const TOUCH: i64 = 4;
    let cells: Vec<&Area> = areas.iter().filter(|area| area.flat.is_some() && !area.is_page).collect();
    let near = |a: i64, b: i64, most: i64| (a - b).abs() <= most;
    let adjacent = |a: &Area, b: &Area| {
        let ([ax0, ay0, ax1, ay1], [bx0, by0, bx1, by1]) = (a.bounds, b.bounds);
        let column = near(bx0, ax0, 3) && near(bx1, ax1, 3) && (near(by0, ay1, TOUCH) || near(ay0, by1, TOUCH));
        let row = near(by0, ay0, 3) && near(by1, ay1, 3) && (near(bx0, ax1, TOUCH) || near(ax0, bx1, TOUCH));
        column || row
    };
    cells.iter().filter(|a| cells.iter().filter(|b| b.id != a.id && adjacent(a, b)).count() >= 2).map(|area| area.id).collect()
}
