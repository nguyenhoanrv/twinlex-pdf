//! The text of a page with its places and styles.

use mupdf::text_page::TextBlockType;
use mupdf::{Font, Page, Point, Quad, Rect, TextCharFlags, TextPageFlags, WriteMode};

use super::overlap;

/// A font whose letters reach less than this above the baseline does not say how high they are.
const MIN_ASCENDER: f32 = 1e-3;
/// A letter this part of its size above the first of its line is raised.
const RAISED: f32 = 0.1;

/// Characters of one style that follow each other on a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub bounds: Rect,
    /// Where the first character stands on the baseline.
    pub origin: Point,
    pub size: f32,
    /// Without the prefix of a font that holds only some glyphs.
    pub font: String,
    pub is_raised: bool,
    pub is_italic: bool,
    pub is_serif: bool,
    pub is_monospaced: bool,
    pub is_bold: bool,
    /// Red, green and blue, from 0 to 1.
    pub color: [f32; 3],
    /// How far the font reaches above and below the baseline, as parts of its size; below is negative.
    pub ascender: f32,
    pub descender: f32,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub bounds: Rect,
    /// Where the text runs: (1, 0) is to the right.
    pub direction: Point,
    /// The block it is in, in [`PageText::blocks`].
    pub block: usize,
    pub spans: Vec<Span>,
    chars: Vec<Char>,
}

#[derive(Clone, Debug)]
struct Char {
    c: char,
    bounds: Rect,
    /// Where its style is in `spans`.
    span: usize,
    origin: Point,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub bounds: Rect,
    /// The line it is on, in [`PageText::lines`].
    pub line: usize,
}

/// Everything a page says, read once.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    pub lines: Vec<Line>,
    /// Where the blocks of text lie.
    pub blocks: Vec<Rect>,
    /// Where images lie.
    pub images: Vec<Rect>,
}

impl PageText {
    /// Reads `page`, without the text outside of it.
    pub fn read(page: &Page) -> Result<Self, mupdf::Error> {
        let flags = TextPageFlags::PRESERVE_LIGATURES
            | TextPageFlags::PRESERVE_WHITESPACE
            | TextPageFlags::PRESERVE_IMAGES
            | TextPageFlags::CLIP
            | TextPageFlags::USE_CID_FOR_UNKNOWN_UNICODE;
        let mut read = Self::default();
        for block in page.to_text_page(flags)?.blocks() {
            match block.r#type() {
                TextBlockType::Image => read.images.push(block.bounds()),
                TextBlockType::Text => {
                    let index = read.blocks.len();
                    let lines: Vec<Line> = block.lines().filter_map(|line| Line::read(&line, index)).collect();
                    if let Some(bounds) = lines.iter().map(|line| line.bounds).reduce(|a, b| a.union(&b)) {
                        read.blocks.push(bounds);
                        read.lines.extend(lines);
                    }
                }
                _ => {}
            }
        }
        Ok(read)
    }

    /// Where each character lies that is not a blank.
    pub fn letters(&self) -> impl Iterator<Item = &Rect> {
        self.lines.iter().flat_map(|line| &line.chars).filter(|found| !found.c.is_whitespace()).map(|found| &found.bounds)
    }

    pub fn words(&self) -> Vec<Word> {
        let mut words: Vec<Word> = Vec::new();
        for (number, line) in self.lines.iter().enumerate() {
            let mut is_open = false;
            for found in &line.chars {
                if found.c.is_whitespace() {
                    is_open = false;
                    continue;
                }
                match words.last_mut().filter(|_| is_open) {
                    Some(word) => {
                        word.text.push(found.c);
                        word.bounds = word.bounds.union(&found.bounds);
                    }
                    None => words.push(Word { text: found.c.into(), bounds: found.bounds, line: number }),
                }
                is_open = true;
            }
        }
        words
    }

    /// The pieces of text whose characters touch `area`, each with only those characters.
    pub fn spans_in(&self, area: &Rect) -> Vec<Span> {
        let lines = self.lines.iter().filter(|line| overlap(&line.bounds, area));
        let in_line = lines.flat_map(|line| {
            let mut found: Vec<(usize, Span)> = Vec::new();
            for one in line.chars.iter().filter(|one| overlap(&one.bounds, area)) {
                match found.last_mut().filter(|(span, _)| *span == one.span) {
                    Some((_, span)) => {
                        span.text.push(one.c);
                        span.bounds = span.bounds.union(&one.bounds);
                    }
                    None => {
                        let whole = &line.spans[one.span];
                        found.push((one.span, Span { text: one.c.into(), bounds: one.bounds, origin: one.origin, ..whole.clone() }));
                    }
                }
            }
            found.into_iter().map(|(_, span)| span)
        });
        in_line.filter(|span| !span.text.trim().is_empty()).collect()
    }

    /// All pieces of text that are more than blanks.
    pub fn spans(&self) -> impl Iterator<Item = &Span> {
        self.lines.iter().flat_map(|line| &line.spans).filter(|span| !span.text.trim().is_empty())
    }
}

/// The first piece in the size that most characters have.
pub fn dominant<'a>(spans: impl IntoIterator<Item = &'a Span>) -> Option<&'a Span> {
    let mut sizes: Vec<(i32, usize, &Span)> = Vec::new();
    for span in spans {
        let (size, length) = ((span.size * 10.0).round() as i32, span.text.trim().chars().count());
        match sizes.iter_mut().find(|(known, ..)| *known == size) {
            Some((_, weight, _)) => *weight += length,
            None => sizes.push((size, length, span)),
        }
    }
    let heaviest = sizes.iter().map(|(_, weight, _)| *weight).max()?;
    sizes.into_iter().find(|(_, weight, _)| *weight == heaviest).map(|(.., span)| span)
}

/// The style of a character, as far as it tells two spans apart.
#[derive(Clone, PartialEq)]
struct Style {
    span: Span,
    argb: u32,
    flags: TextCharFlags,
}

impl Line {
    fn read(line: &mupdf::text_page::TextLine<'_>, block: usize) -> Option<Self> {
        let is_upright = line.wmode() == WriteMode::Horizontal;
        let mut direction = Point::new(1.0, 0.0);
        let mut first: Option<Point> = None;
        let (mut spans, mut chars, mut last) = (Vec::<Span>::new(), Vec::new(), None::<Style>);
        for found in line.chars() {
            let (Some(c), Some(font)) = (found.char(), found.font()) else { continue };
            let (quad, origin, size) = (found.quad(), found.origin(), found.size());
            if first.is_none() {
                direction = direction_of(&quad, is_upright);
            }
            let first = *first.get_or_insert(origin);
            let is_level = is_upright && direction.x == 1.0 && direction.y == 0.0;
            let bounds = bounds_of(&quad, &font, origin, size, direction, is_upright, c);
            let argb = found.argb();
            let has_heights = font.ascender() >= MIN_ASCENDER;
            let style = Style {
                span: Span {
                    text: String::new(),
                    bounds: Rect::new(0.0, 0.0, 0.0, 0.0),
                    origin: Point::new(0.0, 0.0),
                    size,
                    font: plain_name(font.name()).to_owned(),
                    is_raised: is_level && origin.y < first.y - size * RAISED,
                    is_italic: font.is_italic(),
                    is_serif: font.is_serif(),
                    is_monospaced: font.is_monospaced(),
                    is_bold: font.is_bold(),
                    color: [16, 8, 0].map(|shift| (argb >> shift & 255) as f32 / 255.0),
                    ascender: if has_heights { font.ascender() } else { 0.9 },
                    descender: if has_heights { font.descender() } else { -0.1 },
                },
                argb,
                flags: found.flags() - TextCharFlags::SYNTHETIC,
            };
            match spans.last_mut().filter(|_| last.as_ref() == Some(&style)) {
                Some(span) => {
                    span.text.push(c);
                    span.bounds = span.bounds.union(&bounds);
                }
                None => spans.push(Span { text: c.into(), bounds, origin, ..style.span.clone() }),
            }
            last = Some(style);
            chars.push(Char { c, bounds, span: spans.len() - 1, origin });
        }
        let bounds = spans.iter().map(|span| span.bounds).reduce(|a, b| a.union(&b))?;
        Some(Self { bounds, direction, block, spans, chars })
    }

    pub fn text(&self) -> String {
        self.spans.iter().map(|span| &span.text[..]).collect()
    }

    pub fn is_level(&self) -> bool {
        self.direction.y == 0.0
    }
}

/// `ABCDEF+Name` is the name of a font that holds only some glyphs.
fn plain_name(name: &str) -> &str {
    name.split_once('+').filter(|(prefix, _)| prefix.len() == 6).map_or(name, |(_, name)| name)
}

fn direction_of(quad: &Quad, is_upright: bool) -> Point {
    let (from, to) = if is_upright { (quad.ll, quad.lr) } else { (quad.ul, quad.ll) };
    let (x, y) = (to.x - from.x, to.y - from.y);
    let length = x.hypot(y);
    if length > 0.0 { Point::new(x / length, y / length) } else { Point::new(1.0, 0.0) }
}

/// The box of a character. A font that says it is less than a line high, or nothing, gets one line's height in the same proportions:
/// otherwise a click or a search would miss its letters.
fn bounds_of(quad: &Quad, font: &Font, origin: Point, size: f32, direction: Point, is_upright: bool, c: char) -> Rect {
    let (mut above, mut below) = (font.ascender(), font.descender());
    let mut height = above - below + f32::EPSILON;
    if !is_upright || height >= 1.0 {
        return quad.clone().into();
    }
    if above < MIN_ASCENDER {
        (above, below, height) = (0.9, -0.1, 1.0);
    }
    (above, below) = (above / height, below / height);
    let height = above - below;
    let (above, below) = (above * size / height, below * size / height);

    // along the line and across it, from the origin of the character
    let Point { x: cos, y: sin } = direction;
    let along = |point: Point| (point.x - origin.x) * cos + (point.y - origin.y) * sin;
    let across = |point: Point| (point.y - origin.y) * cos - (point.x - origin.x) * sin;
    let is_flipped = cos == 1.0 && across(quad.ul) > 0.0;
    let (top, bottom) = if is_flipped { (above, below) } else { (-above, -below) };
    let left = along(quad.ll).max(0.0);
    let mut right = along(quad.lr);
    if right <= left {
        let advance = font.encode_character(c as i32).and_then(|glyph| font.advance_glyph(glyph));
        right = left + advance.unwrap_or(0.0) * size;
    }
    let corner = |x: f32, y: f32| Point::new(origin.x + x * cos - y * sin, origin.y + x * sin + y * cos);
    Rect::from(Quad::new(corner(left, top), corner(right, top), corner(left, bottom), corner(right, bottom)))
}
