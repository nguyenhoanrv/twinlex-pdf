use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use image::RgbaImage;
use pdfium_render::prelude::*;

use crate::engine::{Engine, Point, Rect, Selection};

/// Environment variable with the path of the PDFium shared library.
pub const LIBRARY_ENV: &str = "PDFIUM_LIBRARY";

/// How far (points) from a character a drag may start or end.
const NEAR: f32 = 12.0;

pub struct Pdfium {
    doc: PdfDocument<'static>,
}

impl Pdfium {
    pub fn open(path: &str, password: Option<&str>) -> Result<Self> {
        // One library per process, so it may live forever.
        static LIBRARY: OnceLock<std::result::Result<pdfium_render::prelude::Pdfium, String>> = OnceLock::new();
        let library = LIBRARY.get_or_init(|| {
            let path = std::env::var(LIBRARY_ENV).map_err(|_| format!("set {LIBRARY_ENV} to the PDFium library"))?;
            let bindings = pdfium_render::prelude::Pdfium::bind_to_library(path).map_err(|e| e.to_string())?;
            Ok(pdfium_render::prelude::Pdfium::new(bindings))
        });
        let pdfium = library.as_ref().map_err(|e| anyhow!("{e}"))?;
        Ok(Self { doc: pdfium.load_pdf_from_file(path, password)? })
    }

    fn page(&self, page: usize) -> Result<PdfPage<'_>> {
        Ok(self.doc.pages().get(page.try_into()?)?)
    }
}

fn rect(r: &PdfRect, height: f32) -> Rect {
    [r.left().value, height - r.top().value, r.right().value, height - r.bottom().value]
}

impl Engine for Pdfium {
    fn page_count(&self) -> usize {
        self.doc.pages().len() as usize
    }

    fn render(&mut self, page: usize, scale: f32) -> Result<RgbaImage> {
        let config = PdfRenderConfig::new().scale_page_by_factor(scale).render_form_data(true);
        Ok(self.page(page)?.render_with_config(&config)?.as_image()?.into_rgba8())
    }

    fn text(&mut self, page: usize) -> Result<String> {
        Ok(self.page(page)?.text()?.all())
    }

    fn select(&mut self, page: usize, from: Point, to: Point) -> Result<Selection> {
        let page = self.page(page)?;
        let height = page.height().value;
        let text = page.text()?;
        let chars = text.chars();
        let near = |p: Point| {
            let t = PdfPoints::new(NEAR);
            chars.get_char_near_point(PdfPoints::new(p.0), t, PdfPoints::new(height - p.1), t).map(|c| c.index())
        };
        let (Some(a), Some(b)) = (near(from), near(to)) else {
            return Ok(Selection::default());
        };
        let (start, end) = (a.min(b), a.max(b));
        let out = (start..=end).filter_map(|i| chars.get(i).ok()?.unicode_char()).collect();
        let rects = text.segments_subset(start, end - start + 1).iter().map(|s| rect(&s.bounds(), height)).collect();
        Ok(Selection { text: out, rects })
    }

    fn search(&mut self, page: usize, needle: &str) -> Result<Vec<Rect>> {
        let page = self.page(page)?;
        let height = page.height().value;
        let text = page.text()?;
        let found = text.search(needle, &PdfSearchOptions::new())?;
        Ok(found
            .iter(PdfSearchDirection::SearchForward)
            .flat_map(|hit| hit.iter().map(|s| rect(&s.bounds(), height)).collect::<Vec<_>>())
            .collect())
    }
}
