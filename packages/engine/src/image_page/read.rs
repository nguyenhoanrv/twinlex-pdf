//! Reading the text of an image page or a figure, with the engine this machine has.

use std::path::Path;

use super::ink;
use crate::env::Env;
use crate::ocr::rapid::{Detection, PICTURES, Rapid};
use crate::ocr::{Bounds, Line, Reading, Word};
use crate::onnx::OnnxError;
use crate::picture::{Picture, median};

/// Names the engine, to try the other one on a Mac.
pub const ENGINE: &str = "TWINLEX_IMAGE_OCR";
/// A page with many lines lower than this part of its height is a page of a document, not a slide.
const DENSE_LINE: f64 = 0.02;
/// Around the ink, as a part of its height.
const INK_MARGIN: f64 = 0.06;
/// PP-OCR's word boxes end too early; as a part of the line's height.
const WORD_PAD: f64 = 0.16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Engine {
    #[cfg_attr(target_os = "macos", default)]
    Vision,
    #[cfg_attr(not(target_os = "macos"), default)]
    Rapid,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{ENGINE}={0:?}: chỉ nhận vision hoặc rapid")]
    Unknown(String),
    #[error("không có engine đọc chữ trang ảnh (cần Apple Vision trên macOS)")]
    Missing,
    #[error(transparent)]
    Onnx(#[from] OnnxError),
    #[error(transparent)]
    Pdf(#[from] mupdf::Error),
    #[cfg(target_os = "macos")]
    #[error(transparent)]
    Vision(#[from] crate::ocr::vision::VisionError),
}

impl Engine {
    /// Apple Vision on macOS, PP-OCR elsewhere, unless the environment names one.
    pub fn choose(env: &Env) -> Result<Self, ReadError> {
        let named = env.get(ENGINE).unwrap_or_default().trim().to_lowercase();
        match named.as_str() {
            "" => Ok(Self::default()),
            "rapid" => Ok(Self::Rapid),
            "vision" if cfg!(target_os = "macos") => Ok(Self::Vision),
            "vision" => Err(ReadError::Missing),
            _ => Err(ReadError::Unknown(named)),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Vision => "Apple Vision",
            Self::Rapid => "RapidOCR",
        }
    }

    /// Whether the lines are those of a book or a paper, in contrast to a slide. PP-OCR's boxes are lower and it cuts lines more often, so
    /// it needs more of them: a slide full of text has up to 34.
    pub fn is_document_page(self, image: &Picture, lines: &[Line]) -> bool {
        let least = if self == Self::Vision { 20 } else { 40 };
        let mut heights: Vec<f64> = lines.iter().map(|line| (line.bounds[3] - line.bounds[1]) / image.height as f64).collect();
        lines.len() >= least && median(&mut heights) < DENSE_LINE
    }
}

/// Reads pictures; holds the models PP-OCR needs.
pub enum Reader {
    Vision,
    Rapid(Box<Rapid>),
}

impl Reader {
    /// `home`: the folder that holds the downloaded models.
    pub fn open(engine: Engine, home: &Path) -> Result<Self, ReadError> {
        Ok(match engine {
            Engine::Vision => Self::Vision,
            Engine::Rapid => Self::Rapid(Box::new(Rapid::load(home, Detection::load(home)?, None)?)),
        })
    }

    /// The lines of a picture from the top, those in one row from the left.
    pub fn read(&mut self, image: &Picture, reading: Reading) -> Result<Vec<Line>, ReadError> {
        let lines = match self {
            #[cfg(target_os = "macos")]
            Self::Vision => crate::ocr::vision::read(image, reading)?,
            #[cfg(not(target_os = "macos"))]
            Self::Vision => return Err(ReadError::Missing),
            Self::Rapid(rapid) => rapid.read_raw(image, PICTURES, reading)?.into_iter().map(|(line, own)| tightened(image, line, own)).collect(),
        };
        Ok(in_rows(lines))
    }
}

/// PP-OCR's line boxes are higher than the text: they shrink to its ink. Not across, because faint letters are no ink. Word boxes the
/// model gave end too early and grow, as far as the next word.
fn tightened(image: &Picture, mut line: Line, words_from_model: bool) -> Line {
    let ground = ink::around(image, &line.bounds, 4).unwrap_or([255; 3]);
    if let Some(found) = ink::measure(image, &line.bounds, ground, &line.words, None, None) {
        let (top, bottom) = (found.bounds[1] as f64, found.bounds[3] as f64);
        let margin = INK_MARGIN * (bottom - top);
        let (top, bottom) = ((top - margin).max(line.bounds[1]), (bottom + margin).min(line.bounds[3]));
        (line.bounds[1], line.bounds[3]) = (top, bottom);
        for word in &mut line.words {
            (word.bounds[1], word.bounds[3]) = (word.bounds[1].max(top), word.bounds[3].min(bottom));
        }
    }
    if words_from_model {
        line.words = padded(&line.bounds, &line.words);
    }
    line
}

fn padded(line: &Bounds, words: &[Word]) -> Vec<Word> {
    let pad = WORD_PAD * (line[3] - line[1]);
    let grown = |(n, word): (usize, &Word)| {
        let left = n.checked_sub(1).map_or(line[0], |before| words[before].bounds[2]);
        let right = words.get(n + 1).map_or(line[2], |after| after.bounds[0]);
        let [x0, y0, x1, y1] = word.bounds;
        let bounds = [x0.min((x0 - pad).max(left)), y0.min(line[1]), x1.max((x1 + pad).min(right)), y1.max(line[3])];
        Word { text: word.text.clone(), bounds }
    };
    words.iter().enumerate().map(grown).collect()
}

/// Lines whose middles are less than half the lower one's height apart are in one row.
pub(super) fn in_rows(mut lines: Vec<Line>) -> Vec<Line> {
    let middle = |line: &Line| (line.bounds[1] + line.bounds[3]) / 2.0;
    let height = |line: &Line| line.bounds[3] - line.bounds[1];
    lines.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
    for row in lines.chunk_by_mut(|a, b| (middle(b) - middle(a)).abs() < 0.5 * height(a).min(height(b))) {
        row.sort_by(|a, b| a.bounds[0].total_cmp(&b.bounds[0]));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, bounds: Bounds) -> Line {
        Line { text: text.into(), confidence: 0.9, bounds, corners: None, words: Vec::new() }
    }

    #[test]
    fn the_environment_names_the_engine() {
        let choose = |name: &str| {
            let mut env = Env::default();
            env.set(ENGINE, name);
            Engine::choose(&env)
        };
        let is_mac = cfg!(target_os = "macos");
        assert_eq!(choose("").unwrap(), if is_mac { Engine::Vision } else { Engine::Rapid });
        assert_eq!(choose(" Rapid ").unwrap(), Engine::Rapid);
        assert_eq!(choose("vision").is_ok(), is_mac, "a named engine is never replaced by the other one");
        assert!(choose("paddle").unwrap_err().to_string().contains("vision hoặc rapid"));
    }

    #[test]
    fn pages_of_documents_are_told_from_slides() {
        let image = Picture::new(1400, 2000, 3);
        for (engine, count, height, is_document) in [
            (Engine::Rapid, 34, 0.0164, false),
            (Engine::Rapid, 50, 0.0127, true),
            (Engine::Rapid, 104, 0.0191, true),
            (Engine::Rapid, 60, 0.03, false),
            (Engine::Vision, 25, 0.015, true),
            (Engine::Vision, 19, 0.015, false),
        ] {
            let lines: Vec<Line> = (0..count).map(|n| line("x", [0.0, 10.0 * n as f64, 100.0, 10.0 * n as f64 + 2000.0 * height])).collect();
            assert_eq!(engine.is_document_page(&image, &lines), is_document, "{engine:?} {count} {height}");
        }
    }

    #[test]
    fn rows_are_told_from_lines_that_touch() {
        let order = |lines: Vec<Line>| in_rows(lines).into_iter().map(|line| line.text).collect::<Vec<_>>();
        let (upper, lower) = (line("upper", [1779.0, 1004.0, 2392.0, 1058.0]), line("lower", [1779.0, 1047.0, 2299.0, 1105.0]));
        assert_eq!(order(vec![lower, upper]), ["upper", "lower"]);
        assert_eq!(order(vec![line("right", [400.0, 506.0, 600.0, 548.0]), line("left", [100.0, 500.0, 300.0, 540.0])]), ["left", "right"]);
    }
}
