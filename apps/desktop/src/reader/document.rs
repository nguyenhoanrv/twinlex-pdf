//! One open PDF on MuPDF: page pictures, text selection, search, the table of contents. Everything here blocks, so callers run it off the UI thread.

use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use anyhow::{Context, Result, bail, ensure};
use desktop_core::contracts::own_files::no_child_starts;
use desktop_core::library_search::{self, Query};
use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};
use mupdf::pdf::PdfPage;
use mupdf::{Colorspace, DestinationKind, Device, DisplayList, IRect, Matrix, MetadataName, Pixmap, Point, Quad, Rect, TextPage, TextPageFlags};
use rayon::{ThreadPool, ThreadPoolBuilder};

use super::geometry::{PageBox, Rotation, contains, union};
use super::layout::{PagePoint, PageSize};
use super::outline::{self, Entry, MID_PAGE, TextLine};
use super::page_cache::Tile;
use crate::notes::text::Letter;

/// Most pixels the picture of a whole page may have (36 MB). Four pages of this size, two in each pane, still fit the page cache, so a page in
/// view is never dropped to make room for another one in view. A page that would need more is drawn in tiles.
pub const MAX_PIXELS: f32 = 9_000_000.0;

/// Pixels of the picture under the tiles: seen until they are drawn.
pub const UNDER_TILES_PIXELS: f32 = 2_000_000.0;

/// Width and height of a tile in pixels (4 MB).
pub const TILE: u32 = 1024;

/// Most separate boxes of a selection on one page; MuPDF stops there.
const MAX_QUADS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageInfo {
    pub size: PageSize,
    pub rotation: Rotation,
}

/// What is selected on one page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectedPart {
    pub page: usize,
    /// On the displayed page.
    pub boxes: Vec<PageBox>,
    pub text: String,
}

/// Text selected on one or more pages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextSelection {
    pub parts: Vec<SelectedPart>,
}

impl TextSelection {
    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(|part| part.boxes.is_empty() || part.text.trim().is_empty())
    }

    pub fn text(&self) -> String {
        self.parts.iter().map(|part| part.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}

/// A place where the searched text stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub page: usize,
    /// One for each line it runs over, on the displayed page.
    pub boxes: Vec<PageBox>,
    /// The text around it.
    pub before: String,
    pub text: String,
    pub after: String,
}

/// Gives the calling thread a store of its own. MuPDF keeps the fonts, colour spaces and pictures it has read in one store for the whole
/// process. Where such an object stands in the page itself, a look into the store compares it with those of every other open document and
/// reads that document too: the app crashed when another thread closed one. Equal references (`5 0 R`) of two documents also count as the
/// same object, so a page could get the font of another book. Each document therefore has its own thread, and each thread its own store.
fn use_own_store() {
    /// Bytes it may hold: it has only what one document was read with. Drawn pictures are in the store all other threads share.
    const SIZE: usize = 128 << 20;

    unsafe extern "C" {
        fn fz_drop_store_context(context: *mut c_void);
        fn fz_new_store_context(context: *mut c_void, size: usize);
    }

    const { assert!(size_of::<mupdf::Context>() == size_of::<*mut c_void>()) };
    // SAFETY: the crate's `Context` holds nothing but the pointer to this thread's context (same size, checked above; the crate's version is
    // fixed), which lives until the thread ends. Dropping gives back the context's share of the store of the process, which the crate's base
    // context keeps alive, and the new one is put in its place; the context drops it when the thread ends. This thread is new and has no
    // document open.
    unsafe {
        let context: *mut c_void = std::mem::transmute(mupdf::Context::get());
        fz_drop_store_context(context);
        fz_new_store_context(context, SIZE);
    }
}

struct Handle {
    doc: mupdf::Document,
    /// The page text was last read from: a drag asks for the same page many times.
    text: Option<(usize, TextPage)>,
    /// The page tiles were last drawn of: a page in view needs several.
    list: Option<(usize, Arc<DisplayList>)>,
}

// SAFETY: a `Handle` is made, used and dropped on the one thread of `Shared::thread`; other threads only keep it.
unsafe impl Send for Handle {}

struct Shared {
    pages: Vec<PageInfo>,
    /// The only thread that reads the document, one caller after the other in the order they came: the next page to show waits for one page of a
    /// running search, not for all of them.
    thread: ThreadPool,
    /// There until the document is closed.
    handle: Mutex<Option<Handle>>,
    /// The text of each page a search has read, so the next search only reads pages with a match.
    texts: Vec<OnceLock<Box<str>>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        // The window closes documents too, and does not wait for it. The thread ends when this is done.
        let handle = std::mem::take(&mut self.handle);
        self.thread.spawn(move || drop(handle));
    }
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
    /// Windows does not let anyone replace a file MuPDF has open, and a rebuild replaces the translation while it is read: there a translation
    /// is read into memory. Originals are never replaced, and they are the large files, so they stay on disk.
    pub fn open(path: &Path) -> Result<Self> {
        let is_translation = path.as_os_str().to_string_lossy().ends_with(".vi.mono.pdf");
        if cfg!(windows) && is_translation { Self::read_whole(path) } else { Self::open_with(path, open_file) }
    }

    /// Opens without keeping the file open.
    #[expect(clippy::disallowed_methods, reason = "called on the thread of the document")]
    pub fn read_whole(path: &Path) -> Result<Self> {
        Self::open_with(path, |path| Ok(mupdf::Document::from_bytes(&std::fs::read(path)?, "application/pdf")?))
    }

    fn open_with(path: &Path, open: fn(&Path) -> Result<mupdf::Document>) -> Result<Self> {
        Self::open_inner(path, open).with_context(|| format!("Không mở được {}", path.display()))
    }

    fn open_inner(path: &Path, open: fn(&Path) -> Result<mupdf::Document>) -> Result<Self> {
        ensure!(path.is_file(), "không có file này");
        let thread = ThreadPoolBuilder::new().num_threads(1).thread_name(|_| "pdf".into()).start_handler(|_| use_own_store()).build()?;
        let (pages, handle) = thread.install(|| {
            let doc = {
                let _for_this_process_only = no_child_starts();
                open(path)?
            };
            if doc.needs_password()? {
                bail!("file có mật khẩu");
            }
            ensure!(doc.is_pdf(), "không phải file PDF");
            // MuPDF repairs a truncated file into a document without pages.
            let count = doc.page_count()?;
            ensure!(count > 0, "file không có trang nào");
            let pages: Vec<PageInfo> = (0..count)
                .map(|i| {
                    let page = PdfPage::try_from(doc.load_page(i)?)?;
                    let bounds = page.bounds()?;
                    Ok(PageInfo {
                        size: PageSize { width: bounds.x1 - bounds.x0, height: bounds.y1 - bounds.y0 },
                        rotation: Rotation::from_degrees(page.rotation()?),
                    })
                })
                .collect::<Result<_>>()?;
            Ok((pages, Handle { doc, text: None, list: None }))
        })?;
        let texts = pages.iter().map(|_| OnceLock::new()).collect();
        Ok(Self(Arc::new(Shared { pages, thread, handle: Mutex::new(Some(handle)), texts })))
    }

    pub fn pages(&self) -> &[PageInfo] {
        &self.0.pages
    }

    /// Runs `f` on the thread of the document and waits for it. `f` must not call this again.
    fn read<T: Send>(&self, f: impl FnOnce(&mut Handle) -> Result<T> + Send) -> Result<T> {
        self.0.thread.install(|| {
            // A panic while the lock was held leaves nothing half-written: the text page is replaced as a whole.
            let mut handle = self.0.handle.lock().unwrap_or_else(PoisonError::into_inner);
            f(handle.as_mut().context("the document is closed")?)
        })
    }

    /// Picture of a page at `scale` pixels per point, at most `MAX_PIXELS`. `None` when `cancelled` was set before it was drawn.
    pub fn picture(&self, page: usize, scale: f32, cancelled: &AtomicBool) -> Result<Option<Arc<RenderImage>>> {
        let size = self.0.pages.get(page).context("no such page")?.size;
        let scale = scale.min((MAX_PIXELS / (size.width * size.height)).sqrt());
        let list = self.read(|handle| {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            Ok(Some(handle.doc.load_page(i32::try_from(page)?)?.to_display_list(true)?))
        })?;
        let Some(list) = list else { return Ok(None) };
        let (w, h) = raster(size, scale);
        draw(&list, size, scale, IRect::new(0, 0, w as i32, h as i32), cancelled)
    }

    /// Picture of one tile of a page.
    pub fn tile(&self, page: usize, tile: Tile, cancelled: &AtomicBool) -> Result<Option<Arc<RenderImage>>> {
        let size = self.0.pages.get(page).context("no such page")?.size;
        let list = self.read(|handle| {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            Ok(Some(match &handle.list {
                Some((p, list)) if *p == page => list.clone(),
                _ => {
                    let list = Arc::new(handle.doc.load_page(i32::try_from(page)?)?.to_display_list(true)?);
                    handle.list = Some((page, list.clone()));
                    list
                }
            }))
        })?;
        let Some(list) = list else { return Ok(None) };
        let (w, h) = raster(size, tile.scale());
        let (left, top) = (tile.column * TILE, tile.row * TILE);
        ensure!(left < w && top < h, "no such tile");
        let area = IRect::new(left as i32, top as i32, (left + TILE).min(w) as i32, (top + TILE).min(h) as i32);
        draw(&list, size, tile.scale(), area, cancelled)
    }

    /// Who wrote it, as the file says.
    pub fn author(&self) -> Option<String> {
        let author = self.read(|handle| Ok(handle.doc.metadata(MetadataName::Author)?)).ok()?;
        Some(author.trim().to_owned()).filter(|author| !author.is_empty())
    }

    /// Picture `width` pixels wide of a part of a page, and its width to height.
    pub fn part(&self, page: usize, area: PageBox, width: f32) -> Result<(Arc<RenderImage>, f32)> {
        let size = self.0.pages.get(page).context("no such page")?.size;
        let (w, h) = ((area[2] - area[0]) * size.width, (area[3] - area[1]) * size.height);
        ensure!(w > 0.0 && h > 0.0, "nothing to draw");
        // A narrow part is not blown up without end, and a tall one stays small.
        let scale = (width / w).min(4.0).min((MAX_PIXELS / 4.0 / (w * h)).sqrt());
        let list = self.read(|handle| Ok(handle.doc.load_page(i32::try_from(page)?)?.to_display_list(true)?))?;
        let (left, top) = (area[0] * size.width * scale, area[1] * size.height * scale);
        let pixels = IRect::new(left as i32, top as i32, (left + w * scale).ceil() as i32, (top + h * scale).ceil() as i32);
        let image = draw(&list, size, scale, pixels, &AtomicBool::new(false))?.context("nothing drawn")?;
        Ok((image, w / h))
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
                selection.parts.push(SelectedPart { page, boxes, text });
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
                parts: vec![SelectedPart { page: at.page, boxes: vec![page.on_page(&w.bounds.into())], text: w.text }],
            }))
        })
    }

    /// The lines whose middle lies in one of `boxes` (on the displayed page).
    pub fn lines_in(&self, page: usize, boxes: &[PageBox]) -> Result<TextSelection> {
        self.with_text(page, |text, info| {
            let mut found = String::new();
            let mut rects = Vec::new();
            for line in text.blocks().flat_map(|b| b.lines().map(|l| line_of(&l, info)).collect::<Vec<_>>()) {
                let (line, rect) = line;
                let (x, y) = ((rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0);
                if !line.trim().is_empty() && boxes.iter().any(|b| contains(*b, x, y, 0.0)) {
                    found.push_str(&line);
                    found.push('\n');
                    rects.push(rect);
                }
            }
            let parts = if rects.is_empty() { Vec::new() } else { vec![SelectedPart { page, boxes: rects, text: found }] };
            Ok(TextSelection { parts })
        })
    }

    /// The letters of a page whose middle lies in one of `boxes` (on the displayed page), in reading order.
    pub fn letters_in(&self, page: usize, boxes: &[PageBox]) -> Result<Vec<Letter>> {
        self.with_text(page, |text, info| {
            let mut letters = chars_of(text, info);
            letters.retain(|(_, place)| place.is_none_or(|b| boxes.iter().any(|a| contains(*a, (b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0, 0.004))));
            Ok(letters)
        })
    }

    /// The places on a page where the text of `query` stands.
    pub fn find(&self, page: usize, query: &Query) -> Result<Vec<Found>> {
        let known = self.0.texts.get(page).context("no such page")?;
        if known.get().is_some_and(|text| query.find(text).is_none()) {
            return Ok(Vec::new());
        }
        self.with_text(page, |text, info| {
            let chars = chars_of(text, info);
            let text = known.get_or_init(|| chars.iter().map(|(c, _)| c).collect::<String>().into());
            // The char each byte belongs to, asked for in rising order.
            let mut starts = text.char_indices().map(|(at, _)| at).enumerate().peekable();
            let mut char_at = |byte: usize| {
                while starts.next_if(|(_, at)| *at < byte).is_some() {}
                starts.peek().map_or(chars.len(), |(index, _)| *index)
            };
            let found = query.find_all(text).into_iter().map(|(start, end)| {
                let (from, to) = (char_at(start), char_at(end));
                let lines = chars[from..to].split(|(_, b)| b.is_none());
                let boxes = lines.filter_map(|line| union(&line.iter().filter_map(|(_, b)| *b).collect::<Vec<_>>())).collect();
                let (before, text, after) = library_search::snippet(text, start, end);
                Found { page, boxes, before, text, after }
            });
            Ok(found.collect())
        })
    }

    /// The table of contents of the file, empty when it has none.
    pub fn outline(&self) -> Result<Vec<Entry>> {
        let entries = self.read(|handle| Ok(handle.doc.outlines()?))?;
        Ok(entries.into_iter().map(|entry| self.entry(entry)).collect())
    }

    fn entry(&self, entry: mupdf::Outline) -> Entry {
        let page = entry.dest.map(|dest| dest.loc.page_number as usize).filter(|page| *page < self.0.pages.len());
        let top = entry.dest.and_then(|dest| match dest.kind {
            DestinationKind::XYZ { top, .. } | DestinationKind::FitH { top } | DestinationKind::FitBH { top } => top,
            _ => None,
        });
        let mid_page = page.zip(top).is_some_and(|(page, top)| top / self.0.pages[page].size.height > MID_PAGE);
        outline::entry(&entry.title, page, mid_page, entry.down.into_iter().map(|e| self.entry(e)).collect())
    }

    /// The lines of horizontal text on a page with their size, to find headings by.
    pub fn text_lines(&self, page: usize) -> Result<Vec<TextLine>> {
        self.with_text(page, |text, _| {
            let mut lines: Vec<TextLine> = Vec::new();
            for block in text.blocks() {
                for line in block.lines() {
                    for c in line.chars() {
                        let quad = c.quad();
                        if (quad.ul.y - quad.ur.y).abs() > 0.1 || quad.ur.x < quad.ul.x {
                            continue;
                        }
                        let (size, baseline) = ((c.size() * 2.0).round() / 2.0, c.origin().y);
                        let letter = c.char().unwrap_or('\u{fffd}');
                        match lines.last_mut() {
                            Some(last) if (last.size - size).abs() < 0.6 && (last.baseline - baseline).abs() < size * 0.3 => last.text.push(letter),
                            _ => lines.push(TextLine { page, size, baseline, text: letter.into() }),
                        }
                    }
                    if let Some(last) = lines.last_mut() {
                        last.text.push(' ');
                    }
                }
            }
            lines.retain(|line| !line.text.trim().is_empty() && line.size > 0.0);
            Ok(lines)
        })
    }

    /// The text of a page, without breaks between the lines.
    pub fn page_text(&self, page: usize) -> Result<String> {
        self.with_text(page, |text, _| {
            let lines = text.blocks().flat_map(|block| block.lines().map(|line| line.chars().filter_map(|c| c.char()).collect::<String>()).collect::<Vec<_>>());
            Ok(lines.collect())
        })
    }

    fn with_text<T: Send>(&self, page: usize, f: impl FnOnce(&mut TextPage, &Bounds) -> Result<T> + Send) -> Result<T> {
        let size = self.0.pages.get(page).context("no such page")?.size;
        self.read(|handle| {
            let loaded = handle.doc.load_page(i32::try_from(page)?)?;
            if handle.text.as_ref().is_none_or(|(p, _)| *p != page) {
                handle.text = Some((page, loaded.to_text_page(TextPageFlags::PRESERVE_WHITESPACE)?));
            }
            let b = loaded.bounds()?;
            let (_, text) = handle.text.as_mut().context("no page text")?;
            f(text, &Bounds { size, origin: (b.x0, b.y0) })
        })
    }

    fn select_on(&self, page: usize, start: Caret, end: Caret) -> Result<(String, Vec<PageBox>)> {
        self.with_text(page, |text, page| {
            let chars = chars_of(text, page);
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

/// Width and height in pixels of a whole page.
fn raster(size: PageSize, scale: f32) -> (u32, u32) {
    ((size.width * scale).round().max(1.0) as u32, (size.height * scale).round().max(1.0) as u32)
}

/// Draws `area`, in pixels of the whole page at `scale`. Only reading a page needs the document; this does not, so both panes can draw at the
/// same time.
fn draw(list: &DisplayList, size: PageSize, scale: f32, area: IRect, cancelled: &AtomicBool) -> Result<Option<Arc<RenderImage>>> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let (w, h) = raster(size, scale);
    let (sx, sy) = (w as f32 / size.width, h as f32 / size.height);
    let bounds = list.bounds();
    // GPUI textures are BGRA, so MuPDF writes that order and nothing has to be swapped.
    let mut pixmap = Pixmap::new_with_rect(&Colorspace::device_bgr(), area, true)?;
    pixmap.clear_with(255)?;
    let device = Device::from_pixmap(&pixmap)?;
    let ctm = Matrix::new(sx, 0.0, 0.0, sy, -bounds.x0 * sx, -bounds.y0 * sy);
    list.run(&device, &ctm, Rect::new(area.x0 as f32, area.y0 as f32, area.x1 as f32, area.y1 as f32))?;
    drop(device);
    let pixels = RgbaImage::from_raw(pixmap.width(), pixmap.height(), pixmap.samples().to_vec()).context("unexpected pixmap layout")?;
    Ok(Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)]))))
}

/// Every character in reading order. A line ends with a break, which has no box.
fn chars_of(text: &TextPage, page: &Bounds) -> Vec<Letter> {
    let mut chars = Vec::new();
    for block in text.blocks() {
        for line in block.lines() {
            chars.extend(line.chars().map(|c| (c.char().unwrap_or('\u{fffd}'), Some(page.on_page(&c.quad())))));
            chars.push(('\n', None));
        }
    }
    chars
}

#[expect(clippy::disallowed_methods, reason = "called on the thread of the document")]
fn open_file(path: &Path) -> Result<mupdf::Document> {
    // MuPDF opens UTF-8 names on Windows and any bytes elsewhere.
    #[cfg(windows)]
    let path = path.to_str().context("tên file có ký tự hỏng")?;
    Ok(mupdf::Document::open(path)?)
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
