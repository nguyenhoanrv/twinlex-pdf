//! What the reader needs from a PDF engine. Coordinates are PDF points from the top left corner of the displayed page.

use anyhow::Result;
use image::RgbaImage;

pub type Point = (f32, f32);

/// x0, y0, x1, y1.
pub type Rect = [f32; 4];

#[derive(Debug, Default)]
pub struct Selection {
    pub text: String,
    pub rects: Vec<Rect>,
}

pub trait Engine {
    fn page_count(&self) -> usize;
    fn render(&mut self, page: usize, scale: f32) -> Result<RgbaImage>;
    fn text(&mut self, page: usize) -> Result<String>;
    /// The text a drag from `from` to `to` selects, in reading order.
    fn select(&mut self, page: usize, from: Point, to: Point) -> Result<Selection>;
    fn search(&mut self, page: usize, needle: &str) -> Result<Vec<Rect>>;
}

pub const NAMES: [&str; 3] = ["mupdf", "pdfium", "hayro"];

#[cfg_attr(not(any(feature = "mupdf", feature = "pdfium", feature = "hayro")), allow(unused_variables))]
pub fn open(name: &str, path: &str, password: Option<&str>) -> Result<Box<dyn Engine>> {
    match name {
        #[cfg(feature = "mupdf")]
        "mupdf" => Ok(Box::new(crate::mupdf_engine::MuPdf::open(path, password)?)),
        #[cfg(feature = "pdfium")]
        "pdfium" => Ok(Box::new(crate::pdfium_engine::Pdfium::open(path, password)?)),
        #[cfg(feature = "hayro")]
        "hayro" => Ok(Box::new(crate::hayro_engine::Hayro::open(path, password)?)),
        _ => anyhow::bail!("engine {name} is not one of {NAMES:?} or was not compiled in"),
    }
}
