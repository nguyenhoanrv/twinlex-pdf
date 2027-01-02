//! Blurs, `dilate` and the opening that keeps long lines.

use super::{Picture, Plane, Raster};

/// `medianBlur(source, 3)` of a one-channel picture, whose border pixels repeat outwards.
pub fn median3(source: &Plane<u8>) -> Plane<u8> {
    let (w, h) = (source.width, source.height);
    let mut out = Raster::new(w, h, 1);
    for y in 0..h {
        let rows = [source.row(y.saturating_sub(1)), source.row(y), source.row((y + 1).min(h - 1))];
        for (x, to) in out.row_mut(y).iter_mut().enumerate() {
            let columns = [x.saturating_sub(1), x, (x + 1).min(w - 1)];
            let mut near = [0u8; 9];
            for (k, v) in near.iter_mut().enumerate() {
                *v = rows[k / 3][columns[k % 3]];
            }
            *to = median_of_nine(near);
        }
    }
    out
}

/// `medianBlur(source, size)` for a large window: the counts of its values move along with it.
pub fn median(source: &Plane<u8>, size: usize) -> Plane<u8> {
    let (w, h, half) = (source.width, source.height, size / 2);
    let mut out = Raster::new(w, h, 1);
    let middle = (size * size / 2) as u32;
    for y in 0..h {
        let rows: Vec<&[u8]> = (0..size).map(|k| source.row((y + k).saturating_sub(half).min(h - 1))).collect();
        let (mut counts, mut value, mut below) = ([0u32; 256], 0usize, 0u32); // `below`: how many are less than `value`
        for k in 0..size {
            let x = k.saturating_sub(half).min(w - 1);
            rows.iter().for_each(|row| counts[usize::from(row[x])] += 1);
        }
        for (x, to) in out.row_mut(y).iter_mut().enumerate() {
            if x > 0 {
                let (gone, new) = ((x - 1).saturating_sub(half), (x + half).min(w - 1));
                for row in &rows {
                    let (gone, new) = (usize::from(row[gone]), usize::from(row[new]));
                    counts[gone] -= 1;
                    counts[new] += 1;
                    below = below + u32::from(new < value) - u32::from(gone < value);
                }
            }
            while below > middle {
                value -= 1;
                below -= counts[value];
            }
            while below + counts[value] <= middle {
                below += counts[value];
                value += 1;
            }
            *to = value as u8;
        }
    }
    out
}

fn median_of_nine(mut v: [u8; 9]) -> u8 {
    // the 19 exchanges of the well-known sorting network
    const EXCHANGES: [(usize, usize); 19] = [
        (1, 2), (4, 5), (7, 8), (0, 1), (3, 4), (6, 7), (1, 2), (4, 5), (7, 8), (0, 3), (5, 8), (4, 7), (3, 6), (1, 4), (2, 5), (4, 7), (4, 2),
        (6, 4), (4, 2),
    ];
    for (a, b) in EXCHANGES {
        let (low, high) = (v[a].min(v[b]), v[a].max(v[b]));
        (v[a], v[b]) = (low, high);
    }
    v[4]
}

fn gaussian(size: usize, sigma: f64) -> Vec<f64> {
    let middle = (size - 1) as f64 / 2.0;
    let weights: Vec<f64> = (0..size).map(|i| (-(i as f64 - middle).powi(2) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f64 = weights.iter().sum();
    weights.into_iter().map(|w| w / sum).collect()
}

/// Mirrors a place beyond the border without repeating the border pixel (`BORDER_REFLECT_101`).
fn mirrored(place: i64, length: usize) -> usize {
    if length == 1 {
        return 0;
    }
    let (mut place, last) = (place, length as i64 - 1);
    while place < 0 || place > last {
        place = if place < 0 { -place } else { 2 * last - place };
    }
    place as usize
}

/// For each pixel of a line, its neighbours under a kernel of `size`.
fn neighbours(length: usize, size: usize) -> Vec<usize> {
    let half = (size / 2) as i64;
    (0..length as i64).flat_map(|x| (-half..=half).map(move |d| mirrored(x + d, length))).collect()
}

/// `GaussianBlur(source, (0, 0), sigma)` of an 8-bit picture, in OpenCV's fixed-point arithmetic.
pub fn blur(source: &Picture, sigma: f64) -> Picture {
    let size = ((sigma * 6.0 + 1.0).round_ties_even() as usize) | 1;
    let weights = fixed(&gaussian(size, sigma));
    let (w, h, n) = (source.width, source.height, source.channels);
    let half = size / 2;
    let near = neighbours(w, size);
    let mut middle: Vec<u16> = Vec::with_capacity(w * h * n);
    let mut line = vec![0u8; (w + 2 * half) * n];
    for y in 0..h {
        let row = source.row(y);
        // the row with its mirrored ends, so that the inner loop needs no look-up
        for x in 0..w + 2 * half {
            let from = if x < half {
                near[x]
            } else if x < w + half {
                x - half
            } else {
                near[(x - half - (w - 1)) + half + (w - 1) * size]
            };
            line[x * n..][..n].copy_from_slice(&row[from * n..][..n]);
        }
        let start = middle.len();
        middle.resize(start + w * n, 0);
        let out = &mut middle[start..];
        for (k, weight) in weights.iter().enumerate() {
            for (to, v) in out.iter_mut().zip(&line[k * n..]) {
                *to += u16::from(*v) * weight;
            }
        }
    }
    let stride = w * n;
    let near = neighbours(h, size);
    let mut out = Raster::new(w, h, n);
    let mut sums = vec![0u32; stride];
    for y in 0..h {
        sums.fill(1 << 15);
        for (row, weight) in near[y * size..][..size].iter().zip(&weights) {
            let weight = u32::from(*weight);
            for (sum, v) in sums.iter_mut().zip(&middle[row * stride..][..stride]) {
                *sum += u32::from(*v) * weight;
            }
        }
        for (to, sum) in out.row_mut(y).iter_mut().zip(&sums) {
            *to = (sum >> 16).min(255) as u8;
        }
    }
    out
}

/// The weights in 1/256, the rounding error of each carried to the next, so that they add up to 256.
fn fixed(weights: &[f64]) -> Vec<u16> {
    let half = weights.len() / 2;
    let mut out = vec![0u16; weights.len()];
    let (mut error, mut sum) = (0.0, 0);
    for n in 0..half {
        let wanted = weights[n] * 256.0 + error;
        let value = wanted.round_ties_even();
        error = wanted - value;
        out[n] = value as u16;
        out[weights.len() - 1 - n] = value as u16;
        sum += value as u16;
    }
    out[half] = 256 - 2 * sum;
    out
}

/// `GaussianBlur(source, (0, 0), sigma)` of a measure.
pub fn blur_plane(source: &Plane<f32>, sigma: f64) -> Plane<f32> {
    let size = ((sigma * 8.0 + 1.0).round_ties_even() as usize) | 1;
    let weights: Vec<f32> = gaussian(size, sigma).into_iter().map(|v| v as f32).collect();
    let (w, h) = (source.width, source.height);
    let near = neighbours(w, size);
    let mut middle = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = source.row(y);
        middle.extend(near.chunks_exact(size).map(|places| places.iter().zip(&weights).map(|(p, v)| row[*p] * v).sum::<f32>()));
    }
    let near = neighbours(h, size);
    let mut out = Raster::new(w, h, 1);
    for (y, rows) in near.chunks_exact(size).enumerate() {
        let to = out.row_mut(y);
        for (row, weight) in rows.iter().zip(&weights) {
            for (to, v) in to.iter_mut().zip(&middle[row * w..][..w]) {
                *to += v * weight;
            }
        }
    }
    out
}

/// `dilate` with a full `size` x `size` kernel: the largest value around each pixel. `size` 2 looks left and up.
pub fn dilate<T: Copy + Default + PartialOrd>(source: &Plane<T>, size: usize) -> Plane<T> {
    let (w, h) = (source.width, source.height);
    let (before, after) = (size / 2, size - 1 - size / 2);
    let larger = |a: T, b: T| if b > a { b } else { a };
    let mut middle = Raster::new(w, h, 1);
    for y in 0..h {
        let row = source.row(y);
        for (x, to) in middle.row_mut(y).iter_mut().enumerate() {
            let near = &row[x.saturating_sub(before)..(x + after + 1).min(w)];
            *to = near.iter().copied().reduce(larger).unwrap_or_default();
        }
    }
    let mut out = Raster::new(w, h, 1);
    for y in 0..h {
        let first = y.saturating_sub(before);
        out.row_mut(y).copy_from_slice(middle.row(first));
        for near in first + 1..(y + after + 1).min(h) {
            for (to, v) in out.row_mut(y).iter_mut().zip(middle.row(near)) {
                *to = larger(*to, *v);
            }
        }
    }
    out
}

/// `morphologyEx(MORPH_OPEN)` with a kernel of 1 x `length` on a line of marks: keeps the runs at least `length` long. A run cut off by the
/// border counts as going on beyond it, and the kernel's anchor is its middle, as in OpenCV.
fn open_line(marks: &[bool], length: usize, out: &mut [bool]) {
    let (before, after) = (length / 2, length - 1 - length / 2);
    let size = marks.len();
    out.fill(false);
    let mut start = 0;
    while start < size {
        if !marks[start] {
            start += 1;
            continue;
        }
        let end = start + marks[start..].iter().take_while(|m| **m).count();
        // where the kernel, as far as it lies in the line, fits into the run
        let first = if start == 0 { 0 } else { start + before };
        let last = if end == size { size } else { end.saturating_sub(after) };
        if first < last {
            out[first.saturating_sub(after)..(last + before).min(size)].fill(true);
        }
        start = end;
    }
}

/// The marks that belong to a horizontal or vertical line of at least `length` pixels.
pub fn long_lines(marks: &Plane<bool>, length: usize) -> Plane<bool> {
    let (w, h) = (marks.width, marks.height);
    let mut out: Plane<bool> = Raster::new(w, h, 1);
    for y in 0..h {
        open_line(marks.row(y), length, out.row_mut(y));
    }
    let (mut column, mut opened) = (vec![false; h], vec![false; h]);
    for x in 0..w {
        column.iter_mut().enumerate().for_each(|(y, v)| *v = marks.data[y * w + x]);
        open_line(&column, length, &mut opened);
        opened.iter().enumerate().filter(|(_, v)| **v).for_each(|(y, _)| out.data[y * w + x] = true);
    }
    out
}
