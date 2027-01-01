//! Turned and slanted copies of a picture: `warpAffine`, `warpPerspective` and the matrices they take.

use super::resize::cubic_weights;
use super::{Picture, Plane, Raster};

/// `[a, b, c, d, e, f]`: (x, y) goes to (ax + by + c, dx + ey + f).
pub type Affine = [f64; 6];

/// Row after row; the last row is the divisor.
pub type Perspective = [f64; 9];

/// `getRotationMatrix2D` with scale 1: a turn around `center`, which a positive angle turns to the left on the screen.
pub fn rotation(center: (f64, f64), degrees: f64) -> Affine {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = center;
    [cos, sin, (1.0 - cos) * x - sin * y, -sin, cos, sin * x + (1.0 - cos) * y]
}

pub fn inverse(m: &Affine) -> Affine {
    let d = 1.0 / (m[0] * m[4] - m[1] * m[3]);
    let (a, b, c, e) = (m[4] * d, -m[1] * d, -m[3] * d, m[0] * d);
    [a, b, -a * m[2] - b * m[5], c, e, -c * m[2] - e * m[5]]
}

pub fn apply(m: &Affine, (x, y): (f64, f64)) -> (f64, f64) {
    (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5])
}

/// Writes the cubic mix of the 16 pixels around a place; beyond the border the border pixels repeat.
fn mix(source: &Picture, (x, y): (f64, f64), out: &mut [u8]) {
    let (wx, wy) = (cubic_weights((x - x.floor()) as f32), cubic_weights((y - y.floor()) as f32));
    let (x, y) = (x.floor() as i64 - 1, y.floor() as i64 - 1);
    let (w, h, n) = (source.width as i64, source.height as i64, source.channels);
    let columns: [usize; 4] = std::array::from_fn(|i| (x + i as i64).clamp(0, w - 1) as usize * n);
    let mut sums = [0f32; 4];
    for (j, wy) in wy.iter().enumerate() {
        let row = source.row((y + j as i64).clamp(0, h - 1) as usize);
        for (column, wx) in columns.iter().zip(wx) {
            let weight = wx * wy;
            for (sum, v) in sums.iter_mut().zip(&row[*column..*column + n]) {
                *sum += weight * f32::from(*v);
            }
        }
    }
    for (to, sum) in out.iter_mut().zip(sums) {
        *to = sum.round_ties_even().clamp(0.0, 255.0) as u8;
    }
}

/// `warpAffine(INTER_CUBIC, BORDER_REPLICATE)`: `matrix` leads from the source to the result.
pub fn affine(source: &Picture, matrix: &Affine, width: usize, height: usize) -> Picture {
    let back = inverse(matrix);
    let n = source.channels;
    let mut out = Raster::new(width, height, n);
    for y in 0..height {
        for (x, to) in out.row_mut(y).chunks_exact_mut(n).enumerate() {
            mix(source, apply(&back, (x as f64, y as f64)), to);
        }
    }
    out
}

/// `warpAffine(INTER_NEAREST)` of a mask, 0 outside it.
pub fn affine_mask(source: &Plane<u8>, matrix: &Affine, width: usize, height: usize) -> Plane<u8> {
    let back = inverse(matrix);
    let mut out = Raster::new(width, height, 1);
    for y in 0..height {
        for (x, to) in out.row_mut(y).iter_mut().enumerate() {
            let place = apply(&back, (x as f64, y as f64));
            let (sx, sy) = (place.0.round_ties_even() as i64, place.1.round_ties_even() as i64);
            if (0..source.width as i64).contains(&sx) && (0..source.height as i64).contains(&sy) {
                *to = source.data[sy as usize * source.width + sx as usize];
            }
        }
    }
    out
}

/// `getPerspectiveTransform`: the matrix that takes four corners to four others. `None` when the corners lie on a line.
pub fn perspective_between(from: &[(f64, f64); 4], to: &[(f64, f64); 4]) -> Option<Perspective> {
    let mut rows = [[0.0; 9]; 8];
    for (n, ((x, y), (u, v))) in from.iter().zip(to).enumerate() {
        rows[n] = [*x, *y, 1.0, 0.0, 0.0, 0.0, -x * u, -y * u, *u];
        rows[n + 4] = [0.0, 0.0, 0.0, *x, *y, 1.0, -x * v, -y * v, *v];
    }
    for column in 0..8 {
        let best = (column..8).max_by(|a, b| rows[*a][column].abs().total_cmp(&rows[*b][column].abs()))?;
        if rows[best][column].abs() < 1e-12 {
            return None;
        }
        rows.swap(column, best);
        let pivot = rows[column];
        for (n, row) in rows.iter_mut().enumerate() {
            if n != column {
                let share = row[column] / pivot[column];
                row.iter_mut().zip(pivot).for_each(|(v, p)| *v -= share * p);
            }
        }
    }
    let mut out = [1.0; 9];
    for (n, row) in rows.iter().enumerate() {
        out[n] = row[8] / row[n];
    }
    Some(out)
}

pub fn perspective_apply(m: &Perspective, (x, y): (f64, f64)) -> (f64, f64) {
    let w = m[6] * x + m[7] * y + m[8];
    ((m[0] * x + m[1] * y + m[2]) / w, (m[3] * x + m[4] * y + m[5]) / w)
}

/// `warpPerspective(INTER_CUBIC, BORDER_REPLICATE)`; `back` leads from the result to the source.
pub fn perspective(source: &Picture, back: &Perspective, width: usize, height: usize) -> Picture {
    let n = source.channels;
    let mut out = Raster::new(width, height, n);
    for y in 0..height {
        for (x, to) in out.row_mut(y).chunks_exact_mut(n).enumerate() {
            mix(source, perspective_apply(back, (x as f64, y as f64)), to);
        }
    }
    out
}
