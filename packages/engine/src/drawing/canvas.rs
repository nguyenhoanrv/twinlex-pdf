//! Drawing text, dots and pictures over what a page shows.

use std::fmt::Write as _;

use mupdf::pdf::{InsertFontOptions, PdfDocument, PdfObject, PdfPage};
use mupdf::{Error, Image, Matrix, Point, Rect};

use super::{Face, Faces};

/// How far the top of a letter leans right, as a part of its height, where the source is italic: the fonts have no italic letters.
pub const SLANT: f32 = 0.2;
/// The control points of a quarter of a circle, as a part of its radius.
const ROUND: f32 = 0.552_285;

/// A piece of text on one line.
#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    /// Where it starts on the baseline.
    pub at: Point,
    pub size: f32,
    pub face: Face,
    /// Red, green and blue, from 0 to 1.
    pub color: [f32; 3],
    pub is_italic: bool,
    /// Where the text runs, in radians; positive goes down to the right.
    pub angle: f32,
}

impl Run {
    pub fn new(text: impl Into<String>, at: Point, size: f32, face: Face, color: [f32; 3]) -> Self {
        Self { text: text.into(), at, size, face, color, is_italic: false, angle: 0.0 }
    }
}

/// Collects what to draw; [`Canvas::commit`] puts it on the page.
pub struct Canvas<'a> {
    document: &'a mut PdfDocument,
    page: &'a mut PdfPage,
    faces: &'a Faces,
    /// From the page as it is shown to the coordinates of its contents.
    to_contents: Matrix,
    /// The fonts in use, by their numbers.
    fonts: Vec<(usize, String)>,
    images: Vec<(String, PdfObject)>,
    operators: String,
}

impl<'a> Canvas<'a> {
    pub fn new(document: &'a mut PdfDocument, page: &'a mut PdfPage, faces: &'a Faces) -> Result<Self, Error> {
        let to_contents = page.ctm()?.invert().ok_or_else(|| Error::InvalidArgument("a page without an area".into()))?;
        Ok(Self { document, page, faces, to_contents, fonts: Vec::new(), images: Vec::new(), operators: String::new() })
    }

    /// The name of the font in the page's resources.
    fn font(&mut self, number: usize) -> Result<String, Error> {
        if let Some((_, name)) = self.fonts.iter().find(|(known, _)| *known == number) {
            return Ok(name.clone());
        }
        let (name, file) = self.faces.file(number);
        let options = InsertFontOptions { fontfile: Some(file), simple: false, ..InsertFontOptions::new(name) };
        let (name, ..) = self.page.insert_font(self.document, &options)?;
        self.fonts.push((number, name.clone()));
        Ok(name)
    }

    fn add(&mut self, operators: std::fmt::Arguments<'_>) {
        self.operators.write_fmt(operators).expect("text grows without errors");
    }

    fn color(&mut self, [red, green, blue]: [f32; 3]) {
        self.add(format_args!("{red:.4} {green:.4} {blue:.4} rg\n"));
    }

    pub fn text(&mut self, run: &Run) -> Result<(), Error> {
        if run.text.is_empty() {
            return Ok(());
        }
        let (sin, cos) = run.angle.sin_cos();
        let slant = if run.is_italic { SLANT } else { 0.0 };
        // letters stand up, while the places on a page count down
        let letters = Matrix::new(cos, sin, slant * cos + sin, slant * sin - cos, run.at.x, run.at.y);
        let Matrix { a, b, c, d, e, f } = letters * &self.to_contents;
        self.color(run.color);
        self.add(format_args!("BT {a:.5} {b:.5} {c:.5} {d:.5} {e:.4} {f:.4} Tm\n"));
        let glyphs: Vec<_> = self.faces.glyphs(run.face, &run.text).collect();
        for piece in glyphs.chunk_by(|a, b| a.font == b.font) {
            let font = self.font(piece[0].font)?;
            self.add(format_args!("{font} {:.4} Tf <", run.size));
            piece.iter().for_each(|glyph| self.add(format_args!("{:04x}", glyph.id)));
            self.add(format_args!("> Tj\n"));
        }
        self.add(format_args!("ET\n"));
        Ok(())
    }

    fn point(&self, x: f32, y: f32) -> Point {
        Point::new(x, y).transform(&self.to_contents)
    }

    /// Round dots of one size.
    pub fn dots(&mut self, centers: &[Point], radius: f32, color: [f32; 3]) {
        self.color(color);
        for center in centers {
            let at = |x: f32, y: f32| self.point(center.x + x * radius, center.y + y * radius);
            let start = at(1.0, 0.0);
            let quarters = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 0.0)];
            let curves = quarters.windows(2).map(|pair| {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                [at(x0 + x1 * ROUND, y0 + y1 * ROUND), at(x1 + x0 * ROUND, y1 + y0 * ROUND), at(x1, y1)]
            });
            let mut path = format!("{:.4} {:.4} m\n", start.x, start.y);
            for [a, b, c] in curves {
                path += &format!("{:.4} {:.4} {:.4} {:.4} {:.4} {:.4} c\n", a.x, a.y, b.x, b.y, c.x, c.y);
            }
            self.operators += &path;
        }
        self.add(format_args!("f\n"));
    }

    /// Fills `area` with `color`.
    pub fn fill(&mut self, area: &Rect, color: [f32; 3]) {
        let (a, b) = (self.point(area.x0, area.y0), self.point(area.x1, area.y1));
        self.color(color);
        self.add(format_args!("{:.4} {:.4} {:.4} {:.4} re f\n", a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs()));
    }

    /// Draws `image` over the whole of `area`.
    pub fn image(&mut self, image: &Image, area: &Rect) -> Result<(), Error> {
        self.image_with_mask(image, None, area)
    }

    /// As [`Canvas::image`]; `mask`, a gray picture of any size, is black where the page stays as it is.
    pub fn image_with_mask(&mut self, image: &Image, mask: Option<&Image>, area: &Rect) -> Result<(), Error> {
        let mut object = self.document.add_image(image)?;
        if let Some(mask) = mask {
            object.dict_put("SMask", self.document.add_image(mask)?)?;
        }
        let name = format!("TwinlexImage{}", object.as_indirect()?);
        // an image is one unit wide and high, and stands on its lower left corner
        let place = Matrix::new(area.x1 - area.x0, 0.0, 0.0, area.y0 - area.y1, area.x0, area.y1);
        let Matrix { a, b, c, d, e, f } = place * &self.to_contents;
        self.add(format_args!("q {a:.5} {b:.5} {c:.5} {d:.5} {e:.4} {f:.4} cm /{name} Do Q\n"));
        self.images.push((name, object));
        Ok(())
    }

    /// Lists the images in the page's resources. Pages may share the list that is there, so the page gets its own.
    fn list_images(&mut self) -> Result<(), Error> {
        if self.images.is_empty() {
            return Ok(());
        }
        let mut resources = self.page.resources()?;
        let mut list = match resources.get_dict("XObject")? {
            Some(list) if list.is_dict()? => list.copy_dict()?,
            _ => self.document.new_dict()?,
        };
        for (name, object) in self.images.drain(..) {
            list.dict_put(name.as_str(), object)?;
        }
        resources.dict_put("XObject", list)
    }

    /// Puts everything on the page, over what it shows.
    pub fn commit(mut self) -> Result<(), Error> {
        if self.operators.is_empty() {
            return Ok(());
        }
        self.list_images()?;
        // what the page does to its graphics state must not reach the new part
        self.page.insert_contents(self.document, b"q\n", false)?;
        self.page.insert_contents(self.document, format!("Q\nq\n{}Q\n", self.operators).as_bytes(), true)?;
        Ok(())
    }
}
