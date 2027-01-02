//! Exports the app's highlights and notes into a PDF as annotations, to open in any PDF viewer.
//!
//! The notes are `notes.json` of the app (packages/contracts/schema/notes.schema.json), coordinates normalised to 0..1 with the origin at top
//! left. Other versions are refused. Each highlight is read by itself: one that is damaged is skipped with a reason.
//!
//! A highlight made on the `--side` side is drawn rectangle by rectangle as saved, except one that needs review (its text is no longer found
//! after a rebuild), which is drawn over the whole paragraph. A highlight made on the other side is converted into one of the whole matching
//! paragraph, whose box is taken from `paragraphs.json`. The note becomes the annotation's content.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use mupdf::color::AnnotationColor;
use mupdf::pdf::{Encryption, PdfDocument, PdfWriteOptions};
use mupdf::{Point, Quad};
use serde_json::{Map, Value, json};
use twinlex_contracts::notes::{Box4, HighlightColor, Side};

use crate::file_errors::open_pdf;
use crate::files::rename_over;
use crate::json::{line, repr, text, truthy};

const MAX_RECTS: usize = 500;
const NOTES_VERSION: f64 = 2.0;
const AUTHOR: &str = "twinlex";
const COLORS: &str = "yellow, blue, red, green";

#[derive(clap::Args)]
pub struct Args {
    /// PDF để gắn annotation (bản gốc hoặc bản dịch)
    pdf: PathBuf,
    /// notes.json của app
    #[arg(long)]
    notes: PathBuf,
    /// bên của PDF này: src là bản gốc, dst là bản dịch
    #[arg(long, value_enum)]
    side: SideArg,
    /// file PDF ghi ra
    #[arg(long)]
    out: PathBuf,
    /// paragraphs.json (mặc định nằm cạnh notes.json)
    #[arg(long)]
    map: Option<PathBuf>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum SideArg {
    Src,
    Dst,
}

#[derive(Debug, thiserror::Error)]
pub enum AnnotateError {
    #[error("{0}")]
    BadFile(String),
    #[error("không mở được {0}: {1}")]
    Open(String, mupdf::Error),
    #[error("không ghi được {0}: {1}")]
    Write(String, Box<dyn std::error::Error>),
}

pub fn run(args: &Args) -> Result<String, AnnotateError> {
    let side = match args.side {
        SideArg::Src => Side::Src,
        SideArg::Dst => Side::Dst,
    };
    annotate(&args.pdf, &args.notes, side, &args.out, args.map.as_deref()).map(|report| line(&report))
}

/// RGB of the app's highlight colors, without their transparency: PDF viewers blend highlights with the text underneath themselves.
fn rgb(color: HighlightColor) -> [f32; 3] {
    let rgb: [u8; 3] = match color {
        HighlightColor::Yellow => [255, 205, 0],
        HighlightColor::Blue => [56, 132, 255],
        HighlightColor::Red => [240, 68, 56],
        HighlightColor::Green => [52, 168, 83],
    };
    rgb.map(|part| f32::from(part) / 255.0)
}

fn load(path: &Path, what: &str) -> Result<Map<String, Value>, AnnotateError> {
    let shown = path.display();
    let bytes = fs::read(path).map_err(|e| AnnotateError::BadFile(format!("không đọc được {what} {shown}: {e}")))?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(data)) => Ok(data),
        Ok(_) => Err(AnnotateError::BadFile(format!("{what} {shown} sai dạng"))),
        Err(e) => Err(AnnotateError::BadFile(format!("{what} {shown} không phải JSON: {e}"))),
    }
}

fn load_highlights(path: &Path) -> Result<Vec<Value>, AnnotateError> {
    let mut notes = load(path, "file ghi chú")?;
    let version = notes.get("version").unwrap_or(&Value::Null);
    if version.as_f64() != Some(NOTES_VERSION) {
        return Err(AnnotateError::BadFile(format!(
            "file ghi chú {} có phiên bản {}, lệnh này chỉ đọc phiên bản {NOTES_VERSION} (highlight có màu)",
            path.display(),
            repr(version)
        )));
    }
    match notes.remove("highlights") {
        Some(Value::Array(highlights)) => Ok(highlights),
        _ => Err(AnnotateError::BadFile("file ghi chú không có danh sách highlights".into())),
    }
}

/// The paragraphs of the map by id; none when the file is missing or broken.
fn load_paragraphs(path: &Path) -> HashMap<String, Value> {
    let Some(Value::Array(paragraphs)) = load(path, "bản đồ đoạn").ok().and_then(|mut map| map.remove("paragraphs")) else {
        return HashMap::new();
    };
    paragraphs.into_iter().filter(Value::is_object).map(|paragraph| (text(&paragraph["id"]), paragraph)).collect()
}

/// A box of four numbers that is not empty, with its corners inside the page.
fn valid_box(value: &Value) -> Option<[f32; 4]> {
    let corners = serde_json::from_value::<Box4>(value.clone()).ok()?.0;
    (corners[2] > corners[0] && corners[3] > corners[1]).then(|| corners.map(|v| v.clamp(0.0, 1.0) as f32))
}

fn valid_boxes(values: &Value) -> Vec<[f32; 4]> {
    values.as_array().into_iter().flatten().filter_map(valid_box).collect()
}

/// A page as it is shown, turned by `rotation`, and the page below that turn.
struct Frame {
    /// Size of the page that is not turned.
    width: f32,
    height: f32,
    rotation: i32,
}

impl Frame {
    /// From the page as it is stored to the page as it is shown.
    fn shown(&self, x: f32, y: f32) -> Point {
        match self.rotation {
            90 => Point::new(self.height - y, x),
            180 => Point::new(self.width - x, self.height - y),
            270 => Point::new(y, self.width - x),
            _ => Point::new(x, y),
        }
    }

    /// The marked area of a normalised box. The app saves the rectangles of a highlight on the page as shown (`turned`), the core the
    /// boxes of paragraphs on the page as stored. The corners are named on the stored page, where the text runs from left to right.
    fn quad(&self, [x0, y0, x1, y1]: [f32; 4], turned: bool) -> Quad {
        let [x0, y0, x1, y1] = match if turned { self.rotation } else { 0 } {
            90 => [y0, 1.0 - x1, y1, 1.0 - x0],
            180 => [1.0 - x1, 1.0 - y1, 1.0 - x0, 1.0 - y0],
            270 => [1.0 - y1, x0, 1.0 - y0, x1],
            _ => [x0, y0, x1, y1],
        };
        let (left, top, right, bottom) = (x0 * self.width, y0 * self.height, x1 * self.width, y1 * self.height);
        Quad::new(self.shown(left, top), self.shown(right, top), self.shown(left, bottom), self.shown(right, bottom))
    }
}

/// Adds one highlight's annotation. The inner error is the reason it was skipped.
fn add_highlight(
    document: &PdfDocument,
    highlight: &Value,
    side: Side,
    paragraphs: &HashMap<String, Value>,
) -> Result<Result<(), String>, mupdf::Error> {
    let pages = u64::try_from(document.page_count()?).unwrap_or(0);
    let exists = |page: &u64| (1..=pages).contains(page);
    let Ok(color) = serde_json::from_value::<HighlightColor>(highlight["color"].clone()) else {
        return Ok(Err(format!("màu {} không hợp lệ (cần {COLORS})", repr(&highlight["color"]))));
    };
    let Some(mut page) = highlight["page"].as_u64().filter(exists) else {
        return Ok(Err(format!("trang {} ngoài tài liệu", repr(&highlight["page"]))));
    };
    let mut boxes = match &highlight["rects"] {
        Value::Array(rects) => rects.iter().take(MAX_RECTS).filter_map(valid_box).collect(),
        _ => Vec::new(),
    };
    let whole = highlight["side"] != side.to_string() || truthy(&highlight["needs_review"]) || boxes.is_empty();
    if whole {
        let paragraph = paragraphs.get(&text(&highlight["paragraph_id"])).unwrap_or(&Value::Null);
        boxes = match (side, &paragraph["src_box"], &paragraph["dst_boxes"]) {
            (_, source, _) if !truthy(source) => Vec::new(),
            (Side::Dst, _, translated) if truthy(translated) => valid_boxes(translated),
            (_, source, _) => valid_box(source).into_iter().collect(),
        };
        if boxes.is_empty() {
            return Ok(Err("không có hình chữ nhật hay đoạn tương ứng".into()));
        }
        page = paragraph["page"].as_u64().filter(exists).unwrap_or(page);
    }
    let mut page = document.load_pdf_page(i32::try_from(page - 1).unwrap_or(i32::MAX))?;
    let (bounds, rotation) = (page.bounds()?, page.rotation()?.rem_euclid(360));
    let (mut width, mut height) = (bounds.width(), bounds.height());
    if rotation % 180 != 0 {
        (width, height) = (height, width);
    }
    let frame = Frame { width, height, rotation };
    let quads: Vec<Quad> = boxes.into_iter().map(|corners| frame.quad(corners, !whole)).collect();
    let mut annotation = page.add_highlight_annotation(quads)?;
    let [red, green, blue] = rgb(color);
    annotation.set_color(AnnotationColor::Rgb { red, green, blue })?;
    annotation.set_author(AUTHOR)?;
    if let Some(note) = highlight["note"].as_str().map(str::trim).filter(|note| !note.is_empty()) {
        annotation.set_contents(note)?;
    }
    annotation.update()?;
    Ok(Ok(()))
}

/// Writes the annotated PDF to `out`. Returns {"annotations": number added, "skipped": [{"id", "reason"}]}.
pub fn annotate(pdf: &Path, notes: &Path, side: Side, out: &Path, map: Option<&Path>) -> Result<Value, AnnotateError> {
    let highlights = load_highlights(notes)?;
    let paragraphs = load_paragraphs(&map.map_or_else(|| notes.with_file_name("paragraphs.json"), Path::to_owned));
    let unreadable = |e| AnnotateError::Open(pdf.display().to_string(), e);
    let document = open_pdf(pdf).map_err(unreadable)?;
    document.page_count().map_err(unreadable)?; // a file that needs a password opens without an error
    let (mut added, mut skipped) = (0, Vec::new());
    for (i, highlight) in highlights.iter().enumerate() {
        let id = highlight.get("id").map_or_else(|| format!("#{i}"), text);
        let outcome = if highlight.is_object() {
            add_highlight(&document, highlight, side, &paragraphs).unwrap_or_else(|e| Err(format!("không thêm được annotation: {e}")))
        } else {
            Err("mục sai dạng".into())
        };
        match outcome {
            Ok(()) => added += 1,
            Err(reason) => skipped.push(json!({"id": id, "reason": reason})),
        }
    }
    save(&document, out).map_err(|e| AnnotateError::Write(out.display().to_string(), e))?;
    Ok(json!({"annotations": added, "skipped": skipped}))
}

/// The file appears under its name only when complete.
fn save(document: &PdfDocument, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(folder) = out.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut temp = out.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let mut options = PdfWriteOptions::default();
    options.set_garbage_level(3).set_compress(true).set_encryption(Encryption::None);
    let saved = document.save_with_options(&temp.to_string_lossy(), options).map_err(Box::from).and_then(|()| Ok(rename_over(&temp, out)?));
    if saved.is_err() {
        let _ = fs::remove_file(&temp);
    }
    saved
}
