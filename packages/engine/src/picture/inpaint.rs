//! Filling painted-over places from their surroundings: Telea's fast marching method, as `cv2.inpaint(INPAINT_TELEA)` does it.
//!
//! Follows the Telea part of the crate `opencv-no-c-photo` 0.1.0 (Apache License 2.0, opencv-no-c contributors), itself a transcription of
//! OpenCV's `inpaint.cpp` (Apache License 2.0, Copyright (C) 2000 Intel Corporation). Changed here: only the surroundings of the masked
//! places are worked on, and pixels are read directly instead of through matrix objects.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

use super::{Picture, Plane, Raster};

const RANGE: i64 = 3;
const KNOWN: u8 = 0;
const BAND: u8 = 1;
const INSIDE: u8 = 2;

/// When the front reaches a place; of equal times, the one noted first comes first.
#[derive(PartialEq)]
struct Arrival(f32, u64);

impl Eq for Arrival {}

impl PartialOrd for Arrival {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Arrival {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0).then(self.1.cmp(&other.1))
    }
}

/// A grid with one pixel more than the picture on every side: what is known, and when the front arrives.
struct Front {
    width: usize,
    height: usize,
    state: Vec<u8>,
    time: Vec<f32>,
}

impl Front {
    fn solve(&self, a: usize, b: usize) -> f32 {
        let (ta, tb) = (self.time[a], self.time[b]);
        match (self.state[a] != INSIDE, self.state[b] != INSIDE) {
            (true, true) if (ta - tb).abs() >= 1.0 => 1.0 + ta.min(tb),
            (true, true) => (ta + tb + (2.0 - (ta - tb) * (ta - tb)).sqrt()) * 0.5,
            (true, false) => 1.0 + ta,
            (false, true) => 1.0 + tb,
            (false, false) => 1.0 + ta.min(tb),
        }
    }

    fn inner(&self, place: usize) -> bool {
        let (x, y) = (place % self.width, place / self.width);
        x > 0 && y > 0 && x + 1 < self.width && y + 1 < self.height
    }

    /// Moves the front from `band` into the places marked [`INSIDE`], calling `fill` on each when the front arrives.
    fn march(&mut self, band: &[usize], mut fill: impl FnMut(&Self, usize)) {
        let w = self.width;
        let mut order = 0;
        let mut waiting = BinaryHeap::new();
        for place in band {
            order += 1;
            waiting.push((Reverse(Arrival(self.time[*place], order)), *place));
        }
        while let Some((_, place)) = waiting.pop() {
            self.state[place] = KNOWN;
            // places in the band and in the hole are inner ones, so they have all four neighbours
            for near in [place - w, place - 1, place + w, place + 1] {
                if self.state[near] != INSIDE || !self.inner(near) {
                    continue;
                }
                let time = self
                    .solve(near - w, near - 1)
                    .min(self.solve(near + w, near - 1))
                    .min(self.solve(near - w, near + 1))
                    .min(self.solve(near + w, near + 1));
                self.time[near] = time;
                fill(self, near);
                self.state[near] = BAND;
                order += 1;
                waiting.push((Reverse(Arrival(time, order)), near));
            }
        }
    }

    /// The change of `value` along one axis, where `step` leads to the next pixel; `both` scales the difference when both sides are known.
    fn slope(&self, place: usize, step: usize, both: f32, value: impl Fn(usize) -> f32) -> f32 {
        match (self.state[place + step] != INSIDE, self.state[place - step] != INSIDE) {
            (true, true) => (value(place + step) - value(place - step)) * both,
            (true, false) => value(place + step) - value(place),
            (false, true) => value(place) - value(place - step),
            (false, false) => 0.0,
        }
    }

    /// The colour of a place from the known ones at most [`RANGE`] away.
    fn color(&self, colors: &[[u8; 3]], place: usize) -> [u8; 3] {
        let w = self.width;
        let (x, y) = ((place % w) as i64, (place / w) as i64);
        let (gx, gy) = (self.slope(place, 1, 0.5, |n| self.time[n]), self.slope(place, w, 0.5, |n| self.time[n]));
        let (mut sum, mut total, mut jx, mut jy) = ([0f32; 3], 1.0e-20f32, [0f32; 3], [0f32; 3]);
        for ny in (y - RANGE).max(1)..=(y + RANGE).min(self.height as i64 - 2) {
            for nx in (x - RANGE).max(1)..=(x + RANGE).min(w as i64 - 2) {
                let near = ny as usize * w + nx as usize;
                let (rx, ry) = ((x - nx) as f32, (y - ny) as f32);
                let square = rx * rx + ry * ry;
                if self.state[near] == INSIDE || square > (RANGE * RANGE) as f32 {
                    continue;
                }
                let square = f64::from(square);
                let nearness = (1.0 / (square * square.sqrt())) as f32;
                let level = (1.0 / (1.0 + f64::from((self.time[near] - self.time[place]).abs()))) as f32;
                let direction = rx * gx + ry * gy;
                let direction = if direction.abs() <= 0.01 { 0.000_001 } else { direction };
                let weight = (nearness * level * direction).abs();
                total += weight;
                for c in 0..3 {
                    let value = |n: usize| f32::from(colors[n][c]);
                    sum[c] += weight * value(near);
                    jx[c] -= weight * self.slope(near, 1, 2.0, value) * rx;
                    jy[c] -= weight * self.slope(near, w, 2.0, value) * ry;
                }
            }
        }
        std::array::from_fn(|c| {
            let value = sum[c] / total + (jx[c] + jy[c]) / ((jx[c] * jx[c] + jy[c] * jy[c]).sqrt() + 1.0e-20);
            (f64::from(value) + 0.5).round_ties_even().clamp(0.0, 255.0) as u8
        })
    }
}

/// Fills the places where `mask` is not 0.
pub fn inpaint(image: &mut Picture, mask: &Plane<u8>) {
    let Some((x0, y0, x1, y1)) = super::shape::bounds(mask) else { return };
    // as far as any weight or slope reaches, and one more
    let margin = 2 * RANGE as usize + 3;
    let (x0, y0) = (x0.saturating_sub(margin), y0.saturating_sub(margin));
    let (x1, y1) = ((x1 + margin).min(image.width), (y1 + margin).min(image.height));
    let mut part = image.crop(x0, y0, x1, y1);
    fill(&mut part, &mask.crop(x0, y0, x1, y1));
    image.paste(&part, x0, y0);
}

fn fill(image: &mut Picture, mask: &Plane<u8>) {
    let (w, h) = (image.width + 2, image.height + 2);
    let mut front = Front { width: w, height: h, state: vec![KNOWN; w * h], time: vec![1.0e6; w * h] };
    let mut colors = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (ix, iy) = (x.clamp(1, w - 2) - 1, y.clamp(1, h - 2) - 1);
            colors.push(image.pixel(ix, iy));
            if front.inner(y * w + x) && mask.data[iy * mask.width + ix] != 0 {
                front.state[y * w + x] = INSIDE;
            }
        }
    }
    let holes: Vec<usize> = (0..w * h).filter(|n| front.state[*n] == INSIDE).collect();
    let at_hole = |n: usize| [n - 1, n + 1, n - w, n + w].iter().any(|p| front.state[*p] == INSIDE);
    let band: Vec<usize> = (0..w * h).filter(|n| front.inner(*n) && front.state[*n] == KNOWN && at_hole(*n)).collect();
    let around: Plane<u8> = super::filter::dilate(&Raster::from_data(w, h, 1, front.state.clone()), 2 * RANGE as usize + 1);
    for place in &band {
        front.state[*place] = BAND;
        front.time[*place] = 0.0;
    }
    // the front also marches outwards, which gives the known places around a hole times below 0
    let ring = |n: usize| front.inner(n) && around.data[n] == INSIDE && front.state[n] == KNOWN;
    let state = (0..w * h).map(|n| if ring(n) { INSIDE } else { KNOWN }).collect();
    let mut outer = Front { width: w, height: h, state, time: front.time.clone() };
    outer.march(&band, |_, _| {});
    for n in 0..w * h {
        if front.state[n] == KNOWN && outer.time[n] < 1.0e5 {
            front.time[n] = -outer.time[n];
        }
    }
    front.march(&band, |front, place| colors[place] = front.color(&colors, place));
    for place in holes {
        image.at_mut(place % w - 1, place / w - 1).copy_from_slice(&colors[place]);
    }
}
