//! Pictures of pages and the operations the image paths need: reading text, measuring it, painting it over.
//!
//! The Python core used OpenCV. These functions repeat its results (the same rounding, borders and defaults), because thresholds measured
//! there are used here unchanged; `tests/picture.rs` compares them with values OpenCV returned.

pub mod draw;
pub mod filter;
pub mod inpaint;
pub mod page;
pub mod resize;
pub mod shape;
pub mod warp;

/// A grid of pixels, row after row, `channels` values each.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster<T> {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: Vec<T>,
}

/// A colour picture. The channels are blue, green, red, in this order, as OpenCV and the models have them.
pub type Picture = Raster<u8>;

/// One number per pixel: a mask (0 or not 0), or a measure.
pub type Plane<T> = Raster<T>;

impl<T: Copy + Default> Raster<T> {
    pub fn new(width: usize, height: usize, channels: usize) -> Self {
        Self { width, height, channels, data: vec![T::default(); width * height * channels] }
    }

    pub fn from_data(width: usize, height: usize, channels: usize, data: Vec<T>) -> Self {
        assert_eq!(data.len(), width * height * channels, "{width}x{height}x{channels}");
        Self { width, height, channels, data }
    }

    pub fn at(&self, x: usize, y: usize) -> &[T] {
        &self.data[(y * self.width + x) * self.channels..][..self.channels]
    }

    pub fn at_mut(&mut self, x: usize, y: usize) -> &mut [T] {
        let start = (y * self.width + x) * self.channels;
        &mut self.data[start..start + self.channels]
    }

    pub fn row(&self, y: usize) -> &[T] {
        &self.data[y * self.width * self.channels..][..self.width * self.channels]
    }

    pub fn row_mut(&mut self, y: usize) -> &mut [T] {
        let stride = self.width * self.channels;
        &mut self.data[y * stride..][..stride]
    }

    /// The part `x0..x1`, `y0..y1`, whose ends must lie in the grid.
    pub fn crop(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> Self {
        let mut data = Vec::with_capacity((x1 - x0) * (y1 - y0) * self.channels);
        for y in y0..y1 {
            data.extend_from_slice(&self.row(y)[x0 * self.channels..x1 * self.channels]);
        }
        Self { width: x1 - x0, height: y1 - y0, channels: self.channels, data }
    }

    /// Copies `part` over this grid with its top left corner at (`x`, `y`).
    pub fn paste(&mut self, part: &Self, x: usize, y: usize) {
        let n = self.channels;
        for row in 0..part.height {
            self.row_mut(y + row)[x * n..(x + part.width) * n].copy_from_slice(part.row(row));
        }
    }

    pub fn map<U: Copy + Default>(&self, change: impl Fn(T) -> U) -> Raster<U> {
        Raster { width: self.width, height: self.height, channels: self.channels, data: self.data.iter().map(|v| change(*v)).collect() }
    }
}

impl Raster<u8> {
    pub fn filled(width: usize, height: usize, color: [u8; 3]) -> Self {
        Self { width, height, channels: 3, data: color.repeat(width * height) }
    }

    pub fn from_rgb(width: usize, height: usize, mut data: Vec<u8>) -> Self {
        data.as_chunks_mut::<3>().0.iter_mut().for_each(|p| p.swap(0, 2));
        Self::from_data(width, height, 3, data)
    }

    pub fn to_rgb(&self) -> Vec<u8> {
        let mut data = self.data.clone();
        data.as_chunks_mut::<3>().0.iter_mut().for_each(|p| p.swap(0, 2));
        data
    }

    /// A PNG file, without a colour profile.
    pub fn to_png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.write_header()?.write_image_data(&self.to_rgb())?;
        Ok(file)
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let p = self.at(x, y);
        [p[0], p[1], p[2]]
    }

    /// `cvtColor(COLOR_BGR2GRAY)`.
    pub fn gray(&self) -> Plane<u8> {
        let data = self.data.as_chunks::<3>().0.iter().map(|p| ((u32::from(p[0]) * 3735 + u32::from(p[1]) * 19235 + u32::from(p[2]) * 9798 + 16384) >> 15) as u8);
        Self { width: self.width, height: self.height, channels: 1, data: data.collect() }
    }

    /// The same picture a quarter turn to the left, as `numpy.rot90`.
    pub fn turned_left(&self) -> Self {
        let n = self.channels;
        let mut out = Self::new(self.height, self.width, n);
        for y in 0..out.height {
            for x in 0..out.width {
                let from = self.at(self.width - 1 - y, x);
                out.at_mut(x, y).copy_from_slice(from);
            }
        }
        out
    }
}

/// `numpy.median`: the mean of the two middle values when their number is even. 0 for no value.
pub fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let middle = values.len() / 2;
    let even = values.len().is_multiple_of(2);
    let (below, upper, _) = values.select_nth_unstable_by(middle, f64::total_cmp);
    if even { (below.iter().copied().fold(f64::MIN, f64::max) + *upper) / 2.0 } else { *upper }
}

/// The median of each channel of some colour pixels; `None` without any.
pub fn median_color<'a>(pixels: impl Iterator<Item = &'a [u8]>) -> Option<[f64; 3]> {
    let mut counts = [[0usize; 256]; 3];
    let mut total = 0;
    for pixel in pixels {
        total += 1;
        for (count, value) in counts.iter_mut().zip(pixel) {
            count[usize::from(*value)] += 1;
        }
    }
    if total == 0 {
        return None;
    }
    let nth = |count: &[usize; 256], n: usize| {
        let mut seen = 0;
        count.iter().position(|c| {
            seen += c;
            seen > n
        })
    };
    Some(counts.map(|count| {
        let (low, high) = (nth(&count, (total - 1) / 2).unwrap_or(0), nth(&count, total / 2).unwrap_or(0));
        (low + high) as f64 / 2.0
    }))
}

/// `numpy.percentile` with its linear interpolation.
pub fn percentile(values: &mut [f32], percent: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let place = (values.len() - 1) as f64 * percent / 100.0;
    let (low, part) = (place.floor() as usize, place.fract());
    let (_, lower, above) = values.select_nth_unstable_by(low, f32::total_cmp);
    let lower = f64::from(*lower);
    let upper = above.iter().copied().reduce(f32::min).map_or(lower, f64::from);
    lower + (upper - lower) * part
}
