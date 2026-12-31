//! One open PDF on MuPDF: page pictures, text selection. Everything here blocks, so callers run it off the UI thread.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result, bail, ensure};
use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};
use mupdf::pdf::PdfPage;
use mupdf::{Colorspace, Device, IRect, Matrix, Pixmap, Point, Quad, Rect, TextPage, TextPageFlags};

use crate::geometry::{PageBox, Rotation, contains};
use crate::layout::{PagePoint, PageSize};

/// Most pixels a page picture may have (64 MB). Beyond it the picture is stretched. Four pages of this size, two in each pane, still fit
/// the page cache, so a page in view is never dropped to make room for another one in view.
pub const MAX_PIXELS: f32 = 16_000_000.0;

/// Most separate boxes of a selection on one page; MuPDF stops there.
const MAX_QUADS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageInfo {
    pub size: PageSize,
    pub rotation: Rotation,
}

/// Text selected on one or more pages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextSelection {
    pub text: String,
    /// Page and boxes on the displayed page.
    pub parts: Vec<(usize, Vec<PageBox>)>,
}

impl TextSelection {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() || self.parts.iter().all(|(_, boxes)| boxes.is_empty())
    }
}

struct Handle {
    doc: mupdf::Document,
    /// The page text was last read from: a drag asks for the same page many times.
    text: Option<(usize, TextPage)>,
}

// SAFETY: MuPDF lets any thread use a document as long as only one does at a time and each has its own context. The `mupdf` crate gives
// every thread a context of its own, and `Handle` is only reached through the mutex in `Shared`.
unsafe impl Send for Handle {}

struct Shared {
    pages: Vec<PageInfo>,
    handle: Mutex<Handle>,
}

#[derive(Clone)]
pub struct Document(Arc<Shared>);

/// Where a selection starts or ends on a page.
#[derive(Clone, Copy)]
enum Caret {
    Start,
    End,
    At(f32, f32),
}

impl Document {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_inner(path).with_context(|| format!("Không mở được {}", path.display()))
    }

    fn open_inner(path: &Path) -> Result<Self> {
        ensure!(path.is_file(), "không có file này");
        // MuPDF opens UTF-8 names on Windows and any bytes elsewhere.
        #[cfg(windows)]
        let path = path.to_str().context("tên file có ký tự hỏng")?;
        let doc = mupdf::Document::open(path)?;
        if doc.needs_password()? {
            bail!("file có mật khẩu");
        }
        ensure!(doc.is_pdf(), "không phải file PDF");
        // MuPDF repairs a truncated file into a document without pages.
        let count = doc.page_count()?;
        ensure!(count > 0, "file không có trang nào");
        let pages = (0..count)
            .map(|i| {
                let page = PdfPage::try_from(doc.load_page(i)?)?;
                let bounds = page.bounds()?;
                Ok(PageInfo {
                    size: PageSize { width: bounds.x1 - bounds.x0, height: bounds.y1 - bounds.y0 },
                    rotation: Rotation::from_degrees(page.rotation()?),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self(Arc::new(Shared { pages, handle: Mutex::new(Handle { doc, text: None }) })))
    }

    pub fn pages(&self) -> &[PageInfo] {
        &self.0.pages
    }

    fn handle(&self) -> MutexGuard<'_, Handle> {
        // A panic while the lock was held leaves nothing half-written: the text page is replaced as a whole.
        self.0.handle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Picture of a page at `scale` pixels per point, at most `MAX_PIXELS`. `None` when `cancelled` was set before it was drawn.
    pub fn picture(&self, page: usize, scale: f32, cancelled: &AtomicBool) -> Result<Option<Arc<RenderImage>>> {
        let size = self.0.pages.get(page).context("no such page")?.size;
        let scale = scale.min((MAX_PIXELS / (size.width * size.height)).sqrt());
        let (list, bounds) = {
            let handle = self.handle();
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let page = handle.doc.load_page(i32::try_from(page)?)?;
            (page.to_display_list(true)?, page.bounds()?)
        };
        // Only reading the page needs the document. Drawing the list does not, so both panes can draw at the same time.
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let (w, h) = ((size.width * scale).round().max(1.0), (size.height * scale).round().max(1.0));
        // GPUI textures are BGRA, so MuPDF writes that order and nothing has to be swapped.
        let mut pixmap = Pixmap::new_with_rect(&Colorspace::device_bgr(), IRect::new(0, 0, w as i32, h as i32), true)?;
        pixmap.clear_with(255)?;
        let device = Device::from_pixmap(&pixmap)?;
        let ctm = Matrix::new(w / size.width, 0.0, 0.0, h / size.height, -bounds.x0 * w / size.width, -bounds.y0 * h / size.height);
        list.run(&device, &ctm, Rect::new(0.0, 0.0, w, h))?;
        drop(device);
        let pixels = RgbaImage::from_raw(pixmap.width(), pixmap.height(), pixmap.samples().to_vec()).context("unexpected pixmap layout")?;
        Ok(Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)]))))
    }

    /// Text between two points, in reading order, across pages.
    pub fn select(&self, from: PagePoint, to: PagePoint) -> Result<TextSelection> {
        let (from, to) = if from.page <= to.page { (from, to) } else { (to, from) };
        let mut selection = TextSelection::default();
        for page in from.page..=to.page {
            let start = if page == from.page { Caret::At(from.x, from.y) } else { Caret::Start };
            let end = if page == to.page { Caret::At(to.x, to.y) } else { Caret::End };
            let (text, boxes) = self.select_on(page, start, end)?;
            if !boxes.is_empty() {
                if !selection.text.is_empty() {
                    selection.text.push('\n');
                }
                selection.text.push_str(&text);
                selection.parts.push((page, boxes));
            }
        }
        Ok(selection)
    }

    /// The word at a point, empty when there is none.
    pub fn word(&self, at: PagePoint) -> Result<TextSelection> {
        self.with_text(at.page, |text, page| {
            let word = text.words().into_iter().find(|w| {
                let b = page.on_page(&w.bounds.into());
                contains(b, at.x / page.size.width, at.y / page.size.height, 0.0)
            });
            Ok(word.map_or_else(TextSelection::default, |w| TextSelection {
                parts: vec![(at.page, vec![page.on_page(&w.bounds.into())])],
                text: w.text,
            }))
        })
    }

    /// The lines whose middle lies in one of `boxes` (on the displayed page).
    pub fn lines_in(&self, page: usize, boxes: &[PageBox]) -> Result<TextSelection> {
        self.with_text(page, |text, info| {
            let mut selection = TextSelection::default();
            let mut rects = Vec::new();
            for line in text.blocks().flat_map(|b| b.lines().map(|l| line_of(&l, info)).collect::<Vec<_>>()) {
                let (line, rect) = line;
                let (x, y) = ((rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0);
                if !line.trim().is_empty() && boxes.iter().any(|b| contains(*b, x, y, 0.0)) {
                    selection.text.push_str(&line);
                    selection.text.push('\n');
                    rects.push(rect);
                }
            }
            if !rects.is_empty() {
                selection.parts.push((page, rects));
            }
            Ok(selection)
        })
    }

    fn with_text<T>(&self, page: usize, f: impl FnOnce(&mut TextPage, &Bounds) -> Result<T>) -> Result<T> {
        let size = self.0.pages.get(page).context("no such page")?.size;
        let mut handle = self.handle();
        let origin = {
            let loaded = handle.doc.load_page(i32::try_from(page)?)?;
            if handle.text.as_ref().is_none_or(|(p, _)| *p != page) {
                handle.text = Some((page, loaded.to_text_page(TextPageFlags::PRESERVE_WHITESPACE)?));
            }
            let b = loaded.bounds()?;
            (b.x0, b.y0)
        };
        let (_, text) = handle.text.as_mut().context("no page text")?;
        f(text, &Bounds { size, origin })
    }

    fn select_on(&self, page: usize, start: Caret, end: Caret) -> Result<(String, Vec<PageBox>)> {
        self.with_text(page, |text, page| {
            // Every character in reading order; a line break has no box.
            let mut chars: Vec<(char, Option<PageBox>)> = Vec::new();
            for block in text.blocks() {
                for line in block.lines() {
                    chars.extend(line.chars().map(|c| (c.char().unwrap_or('\u{fffd}'), Some(page.on_page(&c.quad())))));
                    chars.push(('\n', None));
                }
            }
            let mut boxed = chars.iter().filter_map(|(_, b)| *b);
            let (Some(first), last) = (boxed.next(), boxed.next_back()) else {
                return Ok(Default::default());
            };
            let last = last.unwrap_or(first);
            let point = |caret: Caret| {
                let (x, y) = match caret {
                    Caret::At(x, y) => (x, y),
                    Caret::Start => (first[0] * page.size.width, (first[1] + first[3]) / 2.0 * page.size.height),
                    Caret::End => (last[2] * page.size.width, (last[1] + last[3]) / 2.0 * page.size.height),
                };
                Point::new(x + page.origin.0, y + page.origin.1)
            };
            let boxes: Vec<PageBox> = highlight(text, point(start), point(end))?.iter().map(|q| page.on_page(q)).collect();
            let (Some(first), Some(last)) = (boxes.first(), boxes.last()) else {
                return Ok(Default::default());
            };
            // `mupdf` 0.8 has no `copy_selection` (it is merged upstream, not released). The highlighted characters are one run in
            // reading order, so the first one of the first box and the last one of the last box bound the same text.
            let within = |b: PageBox| move |(_, c): &(char, Option<PageBox>)| {
                c.is_some_and(|c| contains(b, (c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0, 1e-5))
            };
            let from = chars.iter().position(within(*first));
            let to = chars.iter().rposition(within(*last));
            let copied = match (from, to) {
                (Some(from), Some(to)) if from <= to => chars[from..=to].iter().map(|(c, _)| c).collect(),
                _ => String::new(),
            };
            Ok((copied, boxes))
        })
    }
}

/// Size and origin of a displayed page in MuPDF's coordinates.
struct Bounds {
    size: PageSize,
    origin: (f32, f32),
}

impl Bounds {
    fn on_page(&self, q: &Quad) -> PageBox {
        let (xs, ys) = ([q.ul.x, q.ur.x, q.ll.x, q.lr.x], [q.ul.y, q.ur.y, q.ll.y, q.lr.y]);
        let min = |v: [f32; 4]| v.into_iter().fold(f32::INFINITY, f32::min);
        let max = |v: [f32; 4]| v.into_iter().fold(f32::NEG_INFINITY, f32::max);
        [
            (min(xs) - self.origin.0) / self.size.width,
            (min(ys) - self.origin.1) / self.size.height,
            (max(xs) - self.origin.0) / self.size.width,
            (max(ys) - self.origin.1) / self.size.height,
        ]
    }
}

fn line_of(line: &mupdf::TextLine, page: &Bounds) -> (String, PageBox) {
    (line.chars().filter_map(|c| c.char()).collect(), page.on_page(&line.bounds().into()))
}

/// The boxes MuPDF highlights for a drag from `a` to `b`, in reading order.
fn highlight(text: &mut TextPage, a: Point, b: Point) -> Result<Vec<Quad>> {
    let zero = Point::new(0.0, 0.0);
    let mut quads = vec![Quad::new(zero, zero, zero, zero); MAX_QUADS];
    // `highlight_selection` takes `&[Quad]` but writes to it. The opaque pointer keeps the optimizer from assuming the values did not
    // change during the call.
    let ptr = std::hint::black_box(quads.as_mut_ptr());
    // SAFETY: `ptr` points to the MAX_QUADS initialized elements of `quads`, which outlives the slice and is not touched meanwhile.
    let count = text.highlight_selection(a, b, unsafe { std::slice::from_raw_parts(ptr, MAX_QUADS) })?;
    std::hint::black_box(ptr);
    quads.truncate(usize::try_from(count)?);
    Ok(quads)
}
