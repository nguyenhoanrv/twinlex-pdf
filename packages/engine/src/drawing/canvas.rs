//! Drawing text and dots over what a page shows.

use std::fmt::Write as _;

use mupdf::pdf::{InsertFontOptions, PdfDocument, PdfPage};
use mupdf::{Matrix, Point, Rect};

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
    fonts: Vec<(Face, String)>,
    operators: String,
}

impl<'a> Canvas<'a> {
    pub fn new(document: &'a mut PdfDocument, page: &'a mut PdfPage, faces: &'a Faces) -> anyhow::Result<Self> {
        let to_contents = page.ctm()?.invert().ok_or_else(|| anyhow::anyhow!("a page without an area"))?;
        Ok(Self { document, page, faces, to_contents, fonts: Vec::new(), operators: String::new() })
    }

    /// The name of the font in the page's resources.
    fn font(&mut self, face: Face) -> Result<String, mupdf::Error> {
        if let Some((_, name)) = self.fonts.iter().find(|(known, _)| *known == face) {
            return Ok(name.clone());
        }
        let options = InsertFontOptions { fontfile: Some(face.file()), simple: false, ..InsertFontOptions::new(face.name()) };
        let (name, ..) = self.page.insert_font(self.document, &options)?;
        self.fonts.push((face, name.clone()));
        Ok(name)
    }

    fn add(&mut self, operators: std::fmt::Arguments<'_>) {
        self.operators.write_fmt(operators).expect("text grows without errors");
    }

    fn color(&mut self, [red, green, blue]: [f32; 3]) {
        self.add(format_args!("{red:.4} {green:.4} {blue:.4} rg\n"));
    }

    pub fn text(&mut self, run: &Run) -> Result<(), mupdf::Error> {
        if run.text.is_empty() {
            return Ok(());
        }
        let font = self.font(run.face)?;
        let (sin, cos) = run.angle.sin_cos();
        let slant = if run.is_italic { SLANT } else { 0.0 };
        // letters stand up, while the places on a page count down
        let letters = Matrix::new(cos, sin, slant * cos + sin, slant * sin - cos, run.at.x, run.at.y);
        let Matrix { a, b, c, d, e, f } = letters * &self.to_contents;
        self.color(run.color);
        self.add(format_args!("BT {font} {:.4} Tf {a:.5} {b:.5} {c:.5} {d:.5} {e:.4} {f:.4} Tm <", run.size));
        for glyph in self.faces.glyphs(run.face, &run.text) {
            self.add(format_args!("{glyph:04x}"));
        }
        self.add(format_args!("> Tj ET\n"));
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

    /// Puts everything on the page, over what it shows.
    pub fn commit(self) -> Result<(), mupdf::Error> {
        if self.operators.is_empty() {
            return Ok(());
        }
        // what the page does to its graphics state must not reach the new part
        self.page.insert_contents(self.document, b"q\n", false)?;
        self.page.insert_contents(self.document, format!("Q\nq\n{}Q\n", self.operators).as_bytes(), true)?;
        Ok(())
    }
}
