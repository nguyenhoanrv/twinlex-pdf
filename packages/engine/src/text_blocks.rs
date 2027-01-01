//! The blocks of text on a page, as PyMuPDF's `get_text("blocks")` gives them: the boxes Twinlex compares and keeps in its files are PyMuPDF's.

use mupdf::pdf::PdfPage;
use mupdf::text_page::TextBlockType;
use mupdf::{Device, DisplayList, Error, Matrix, Point, Rect, TextChar, TextLine, TextPageFlags, WriteMode};

pub struct Block {
    /// Every line ends with a line break.
    pub text: String,
    /// In points, from the top left corner of the page as it is without its rotation.
    pub bounds: Rect,
}

pub struct PageText {
    pub width: f32,
    pub height: f32,
    pub blocks: Vec<Block>,
}

/// Reads a page, and turns it upright for that; only the page in memory changes.
pub fn read(page: &mut PdfPage) -> Result<PageText, Error> {
    if page.rotation()? != 0 {
        page.set_rotation(0)?;
    }
    let bounds = page.bounds()?;
    let flags = TextPageFlags::PRESERVE_LIGATURES
        | TextPageFlags::PRESERVE_WHITESPACE
        | TextPageFlags::CLIP
        | TextPageFlags::USE_CID_FOR_UNKNOWN_UNICODE;
    // An empty text page, filled by running the page: `to_text_page` leaves out annotations and form fields, and a display list loses spaces.
    let text = DisplayList::new(bounds)?.to_text_page(flags)?;
    page.run(&Device::from_text_page(&text, flags)?, &Matrix::IDENTITY)?;
    let mut blocks = Vec::new();
    for block in text.blocks().filter(|block| block.r#type() == TextBlockType::Text) {
        let (mut text, mut area) = (String::new(), None);
        let mut last = None;
        for line in block.lines() {
            let direction = direction(&line);
            let mut line_area = None;
            for c in line.chars() {
                let found = character_bounds(line.wmode(), direction, &c);
                if !overlap(&bounds, &found) {
                    continue;
                }
                let value = c.char().unwrap_or(char::REPLACEMENT_CHARACTER);
                text.push(value);
                last = Some(value);
                line_area = Some(union(line_area, found));
            }
            let Some(line_area) = line_area else { continue };
            if last != Some('\n') && !is_empty(&line_area) {
                text.push('\n');
            }
            area = Some(union(area, line_area));
        }
        if let Some(bounds) = area.filter(|area| !is_empty(area)) {
            blocks.push(Block { text, bounds });
        }
    }
    Ok(PageText { width: bounds.x1 - bounds.x0, height: bounds.y1 - bounds.y0, blocks })
}

fn is_empty(area: &Rect) -> bool {
    area.x0 >= area.x1 || area.y0 >= area.y1
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && a.y0 < b.y1 && a.x1 > b.x0 && a.y1 > b.y0
}

fn union(a: Option<Rect>, b: Rect) -> Rect {
    a.map_or(b, |a| Rect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1)))
}

fn around(points: [Point; 4]) -> Rect {
    let xs = points.map(|p| p.x);
    let ys = points.map(|p| p.y);
    let least = |values: [f32; 4]| values.into_iter().fold(f32::INFINITY, f32::min);
    let most = |values: [f32; 4]| values.into_iter().fold(f32::NEG_INFINITY, f32::max);
    Rect::new(least(xs), least(ys), most(xs), most(ys))
}

/// Cosine and sine of the angle a line runs in. Its characters tell, except the spaces: MuPDF adds some, which reach from one character to the
/// next and may slant.
fn direction(line: &TextLine<'_>) -> (f32, f32) {
    let run = |c: TextChar<'_>| {
        let quad = c.quad();
        let (dx, dy) = (quad.lr.x - quad.ll.x, quad.lr.y - quad.ll.y);
        let length = dx.hypot(dy);
        (length > 0.0 && !c.char().is_some_and(char::is_whitespace)).then_some((dx / length, dy / length))
    };
    line.chars().find_map(run).unwrap_or((1.0, 0.0))
}

/// The box PyMuPDF gives a character. MuPDF's own is as high as the font's ascender and descender say; where these are less than the font
/// size together, PyMuPDF stretches them to it.
fn character_bounds(mode: WriteMode, (cos, sin): (f32, f32), c: &TextChar<'_>) -> Rect {
    let (quad, size, origin) = (c.quad(), c.size(), c.origin());
    let own = around([quad.ul, quad.ur, quad.ll, quad.lr]);
    if mode != WriteMode::Horizontal {
        let top = if own.y1 < own.y0 + size { own.y1 - size } else { own.y0 };
        return Rect::new(own.x0, top, own.x1, own.y1);
    }
    let Some(font) = c.font() else { return own };
    let (mut up, mut down) = (font.ascender(), font.descender());
    if up - down + f32::EPSILON >= 1.0 {
        return own;
    }
    if up < 1e-3 {
        (up, down) = (0.9, -0.1); // a font without shapes, as OCR programs use
    }
    let whole = up - down;
    (up, down) = (up * size / whole, down * size / whole);
    let level = Matrix::new(cos, -sin, sin, cos, 0.0, 0.0);
    let back = Matrix::new(cos, sin, -sin, if cos == -1.0 { 1.0 } else { cos }, 0.0, 0.0);
    let levelled = |p: &Point| level.transform_xy(p.x - origin.x, p.y - origin.y);
    let (top, left, mut right) = (levelled(&quad.ul).1, levelled(&quad.ll).0.max(0.0), levelled(&quad.lr).0);
    if right < left + f32::EPSILON {
        let glyph = c.char().and_then(|c| font.encode_character(c as i32).ok()).unwrap_or(0);
        right = left + font.advance_glyph(glyph).unwrap_or(0.0) * size;
    }
    let (top, bottom) = if cos == 1.0 && top > 0.0 { (up, down) } else { (-up, -down) };
    around([(left, top), (right, top), (left, bottom), (right, bottom)].map(|(x, y)| {
        let (x, y) = back.transform_xy(x, y);
        Point::new(x + origin.x, y + origin.y)
    }))
}
