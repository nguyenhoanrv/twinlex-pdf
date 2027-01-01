//! `cv2.resize`: linear and cubic for colour pictures, area for measures.

use super::{Picture, Raster};

const BITS: i32 = 11;
const ONE: f32 = (1 << BITS) as f32;

/// For each pixel of a line of `to` pixels: the first source pixel, and how far the centre lies beyond it.
fn places(from: usize, to: usize) -> Vec<(i64, f32)> {
    let scale = 1.0 / (to as f64 / from as f64);
    (0..to)
        .map(|n| {
            let center = ((n as f64 + 0.5) * scale - 0.5) as f32;
            let first = center.floor();
            (first as i64, center - first)
        })
        .collect()
}

/// `INTER_LINEAR`, the default.
pub fn linear(source: &Picture, width: usize, height: usize) -> Picture {
    if (width, height) == (source.width, source.height) {
        return source.clone();
    }
    Raster::from_data(width, height, 3, crate::layout::picture::resize(&source.data, source.width, source.height, width, height))
}

/// The four weights of OpenCV's cubic interpolation, `part` of a pixel beyond the second.
pub fn cubic_weights(part: f32) -> [f32; 4] {
    const A: f32 = -0.75;
    let first = ((A * (part + 1.0) - 5.0 * A) * (part + 1.0) + 8.0 * A) * (part + 1.0) - 4.0 * A;
    let second = ((A + 2.0) * part - (A + 3.0)) * part * part + 1.0;
    let rest = 1.0 - part;
    let third = ((A + 2.0) * rest - (A + 3.0)) * rest * rest + 1.0;
    [first, second, third, 1.0 - first - second - third]
}

/// `INTER_CUBIC`.
pub fn cubic(source: &Picture, width: usize, height: usize) -> Picture {
    let n = source.channels;
    let steps = |from: usize, to: usize| -> Vec<([usize; 4], [i32; 4])> {
        places(from, to)
            .into_iter()
            .map(|(first, part)| {
                let at = [-1, 0, 1, 2].map(|d| (first + d).clamp(0, from as i64 - 1) as usize);
                (at, cubic_weights(part).map(|w| (w * ONE).round_ties_even() as i32))
            })
            .collect()
    };
    let (across, down) = (steps(source.width, width), steps(source.height, height));
    let stretched: Vec<i32> = (0..source.height)
        .flat_map(|y| {
            let row = source.row(y);
            across.iter().flat_map(move |(at, w)| (0..n).map(move |c| (0..4).map(|k| i32::from(row[at[k] * n + c]) * w[k]).sum::<i32>()))
        })
        .collect();
    let stride = width * n;
    let mut out = Raster::new(width, height, n);
    for (y, (at, w)) in down.iter().enumerate() {
        let rows = at.map(|r| &stretched[r * stride..][..stride]);
        for (x, to) in out.row_mut(y).iter_mut().enumerate() {
            let sum: i64 = (0..4).map(|k| i64::from(rows[k][x]) * i64::from(w[k])).sum();
            *to = ((sum + (1 << (2 * BITS - 1))) >> (2 * BITS)).clamp(0, 255) as u8;
        }
    }
    out
}

/// `INTER_AREA` of a one-channel measure: the mean of the covered area when it shrinks both ways, otherwise the linear mix OpenCV falls
/// back to.
pub fn area(source: &Raster<f32>, width: usize, height: usize) -> Raster<f32> {
    assert_eq!(source.channels, 1);
    if (width, height) == (source.width, source.height) {
        return source.clone();
    }
    let shrinks = source.width >= width && source.height >= height;
    let steps = |from: usize, to: usize| -> Vec<Vec<(usize, f32)>> {
        let scale = 1.0 / (to as f64 / from as f64);
        (0..to)
            .map(|n| {
                if shrinks {
                    return covered(n as f64 * scale, scale, from);
                }
                let first = (n as f64 * scale).floor();
                let part = ((n + 1) as f64 - (first + 1.0) * (to as f64 / from as f64)) as f32;
                let part = if part <= 0.0 { 0.0 } else { part - part.floor() };
                let first = (first as usize).min(from - 1);
                if first + 1 >= from { vec![(first, 1.0)] } else { vec![(first, 1.0 - part), (first + 1, part)] }
            })
            .collect()
    };
    let (across, down) = (steps(source.width, width), steps(source.height, height));
    let mut out = Raster::new(width, height, 1);
    for (y, rows) in down.iter().enumerate() {
        for (x, columns) in across.iter().enumerate() {
            out.data[y * width + x] =
                rows.iter().map(|(r, wr)| columns.iter().map(|(c, wc)| source.data[r * source.width + c] * wc).sum::<f32>() * wr).sum();
        }
    }
    out
}

/// The source pixels a target pixel covers, from `start` on, with their shares.
fn covered(start: f64, scale: f64, from: usize) -> Vec<(usize, f32)> {
    let end = start + scale;
    let size = scale.min(from as f64 - start);
    let (first, last) = (start.ceil() as usize, (end.floor() as usize).min(from - 1));
    let first = first.min(last);
    let mut out = Vec::with_capacity(last - first + 2);
    if first as f64 - start > 1e-3 {
        out.push((first - 1, ((first as f64 - start) / size) as f32));
    }
    out.extend((first..last).map(|n| (n, (1.0 / size) as f32)));
    if end - last as f64 > 1e-3 {
        out.push((last, ((end - last as f64).min(1.0).min(size) / size) as f32));
    }
    out
}
