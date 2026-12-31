use anyhow::{Context as _, Result, anyhow, bail};
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
    interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{BezPath, Rect as KRect};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use image::RgbaImage;

use crate::engine::{Engine, Point, Rect, Selection};

pub struct Hayro {
    pdf: &'static Pdf,
    cache: RenderCache<'static>,
}

impl Hayro {
    pub fn open(path: &str, password: Option<&str>) -> Result<Self> {
        let data = std::fs::read(path)?;
        let pdf = match password {
            Some(password) => Pdf::new_with_password(data, password),
            None => Pdf::new(data),
        }
        .map_err(|e| anyhow!("{e:?}"))?;
        // The render cache borrows the document; one document per process, so it may live forever.
        Ok(Self { pdf: Box::leak(Box::new(pdf)), cache: RenderCache::new() })
    }

    fn page(&self, page: usize) -> Result<&'static Page<'static>> {
        self.pdf.pages().get(page).context("no such page")
    }
}

/// Collects characters in drawing order. hayro has no lines, words or reading order.
#[derive(Default)]
struct Characters(String);

impl Device<'_> for Characters {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, _: DrawProps<'_>, _: &DrawMode) {
        for glyph in run.glyphs() {
            match glyph.as_unicode() {
                Some(BfString::Char(c)) => self.0.push(c),
                Some(BfString::String(s)) => self.0.push_str(&s),
                None => self.0.push('\u{fffd}'),
            }
        }
    }
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

impl Engine for Hayro {
    fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    fn render(&mut self, page: usize, scale: f32) -> Result<RgbaImage> {
        let settings = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let pixmap = render(self.page(page)?, &self.cache, &InterpreterSettings::default(), &RenderSettings::default(), &settings);
        let (w, h) = (pixmap.width().into(), pixmap.height().into());
        // The background is opaque, so premultiplied and straight alpha are the same bytes.
        RgbaImage::from_raw(w, h, pixmap.data_as_u8_slice().to_vec()).context("unexpected pixmap layout")
    }

    fn text(&mut self, page: usize) -> Result<String> {
        let page = self.page(page)?;
        let (w, h) = page.render_dimensions();
        let cache = InterpreterCache::new();
        let transform = page.initial_transform(true).to_kurbo();
        let area = KRect::new(0.0, 0.0, w.into(), h.into());
        let mut context = Context::new(transform, area, &cache, page.xref(), InterpreterSettings::default());
        let mut out = Characters::default();
        interpret_page(page, &mut context, &mut out);
        Ok(out.0)
    }

    fn select(&mut self, _: usize, _: Point, _: Point) -> Result<Selection> {
        bail!("hayro has no text selection")
    }

    fn search(&mut self, _: usize, _: &str) -> Result<Vec<Rect>> {
        bail!("hayro has no text search")
    }
}
