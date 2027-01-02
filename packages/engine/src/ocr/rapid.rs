//! Reads text with PP-OCRv6 (the small models) through ONNX Runtime, in the steps of RapidOCR 3.10 (Apache License 2.0, RapidAI and
//! PaddlePaddle authors), which the Python core used: the same text and boxes, so translations already paid for are found again.
//!
//! The crate `oar-ocr` was tried first. It feeds the detection model colours normalised with the values of ImageNet, while this model
//! expects every channel from -1 to 1; text cells that stand close together then come out as one line.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use ort::session::Session;
use ort::value::TensorRef;
use twinlex_contracts::cjk::has_foreign_script;

use super::rapid_boxes::{self, length};
use super::rapid_text::{self, Decoded};
use super::words::{by_length, by_script, script_runs};
use super::{Bounds, Corners, Line, Reading, Word, around, slanted};
use crate::downloads::OCR_MODELS;
use crate::onnx::{self, OnnxError};
use crate::picture::warp::{perspective, perspective_between};
use crate::picture::{Picture, Raster, resize};

/// How far boxes are widened on dense pages of documents; more would make neighbouring lines overlap.
pub const PAGES: f64 = 1.6;
/// On slides and photos wider boxes read more exactly.
pub const PICTURES: f64 = 1.8;

const LONGEST_SIDE: f64 = 2000.0;
const SHORTEST_SIDE: f64 = 30.0;
/// A picture wider than this many times its height gets a black margin above and below.
const WIDEST: f64 = 8.0;
const DETECTION_SIDE: f64 = 736.0;
/// Width and height of what the recognition model reads, when the line is not longer.
const LINE: (usize, usize) = (320, 48);
const MIN_CONFIDENCE: f64 = 0.5;

/// The model that finds lines. It needs about 1 GB for a moment to look at a page, so all readers of a run share one and take turns; it uses
/// every core for itself.
#[derive(Clone)]
pub struct Detection(Arc<Mutex<Session>>);

impl Detection {
    /// `home`: the folder that holds the downloaded models, see [`OCR_MODELS`].
    pub fn load(home: &Path) -> Result<Self, OnnxError> {
        Ok(Self(Arc::new(Mutex::new(open(home, OCR_MODELS.files[0].name, None)?))))
    }
}

/// Both models, ready to run. One of them serves one thread at a time.
pub struct Rapid {
    detection: Detection,
    recognition: Session,
    characters: Vec<String>,
}

/// The lines on a picture, not read yet.
pub struct Found {
    prepared: Prepared,
    /// In pixels of the prepared picture.
    lines: Vec<Corners>,
}

/// A line as the models give it.
struct Raw {
    corners: Corners,
    decoded: Decoded,
    words: Vec<Word>,
}

impl Rapid {
    /// `threads`: for reading the lines of one picture; `None` leaves it to ONNX Runtime.
    pub fn load(home: &Path, detection: Detection, threads: Option<usize>) -> Result<Self, OnnxError> {
        let recognition = open(home, OCR_MODELS.files[1].name, threads)?;
        let names = recognition.metadata().map_err(OnnxError::of)?.custom("character");
        let names = names.ok_or_else(|| OnnxError("model đọc chữ không có bảng chữ".into()))?;
        // class 0 is no character, and the last one is the blank
        let characters = std::iter::once("").chain(names.lines()).chain([" "]).map(str::to_owned).collect();
        Ok(Self { detection, recognition, characters })
    }

    /// The lines of a picture, in rows from the top. `unclip`: [`PAGES`] or [`PICTURES`].
    pub fn read(&mut self, image: &Picture, unclip: f64, reading: Reading) -> Result<Vec<Line>, OnnxError> {
        Ok(self.read_raw(image, unclip, reading)?.into_iter().map(|(line, _)| line).collect())
    }

    /// Like [`Rapid::read`], and whether the boxes of the words come from the model.
    pub fn read_raw(&mut self, image: &Picture, unclip: f64, reading: Reading) -> Result<Vec<(Line, bool)>, OnnxError> {
        let found = self.find(image, unclip)?;
        self.read_found(image, &found, reading)
    }

    /// Reads the lines found on `image`.
    pub fn read_found(&mut self, image: &Picture, found: &Found, reading: Reading) -> Result<Vec<(Line, bool)>, OnnxError> {
        let raw = self.recognized(image, found)?;
        Ok(raw.into_iter().filter_map(|raw| line(raw, reading)).collect())
    }

    /// `unclip`: as for [`Rapid::read`].
    pub fn find(&self, image: &Picture, unclip: f64) -> Result<Found, OnnxError> {
        let prepared = Prepared::of(image);
        let (width, height) = (prepared.image.width, prepared.image.height);
        let scale = (DETECTION_SIDE / width.min(height) as f64).max(1.0);
        let (to_width, to_height) = (in_steps(width as f64 * scale), in_steps(height as f64 * scale));
        if to_width == 0 || to_height == 0 {
            return Ok(Found { prepared, lines: Vec::new() });
        }
        let small = resize::linear(&prepared.image, to_width, to_height);
        let mut input = vec![0f32; 3 * to_width * to_height];
        normalize(&small, to_width, &mut input);
        let input = TensorRef::from_array_view(([1, 3, to_height, to_width], &*input)).map_err(OnnxError::of)?;
        let mut detection = self.detection.0.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = detection.run(ort::inputs![input]).map_err(OnnxError::of)?;
        let (_, sure) = answer[0].try_extract_tensor::<f32>().map_err(OnnxError::of)?;
        let sure = Raster::from_data(to_width, to_height, 1, sure.to_vec());
        let lines = rapid_boxes::lines(&sure, width, height, unclip);
        Ok(Found { prepared, lines })
    }

    fn recognized(&mut self, image: &Picture, Found { prepared, lines }: &Found) -> Result<Vec<Raw>, OnnxError> {
        let mut out = Vec::new();
        for corners in lines {
            let Some(cut) = cut_out(&prepared.image, corners) else { continue };
            let decoded = recognize(&mut self.recognition, &self.characters, &cut)?;
            if decoded.text.trim().is_empty() || decoded.confidence < MIN_CONFIDENCE {
                continue;
            }
            let corners = prepared.back(*corners, image);
            let (width, height) = ((cut.width as f64 * prepared.ratio.0).round_ties_even(), (cut.height as f64 * prepared.ratio.1).round_ties_even());
            let words = decoded.words(&corners, width, height);
            out.push(Raw { corners, decoded, words });
        }
        Ok(out)
    }
}

fn open(home: &Path, name: &str, threads: Option<usize>) -> Result<Session, OnnxError> {
    let mut options = onnx::session()?.with_execution_providers([ort::ep::CPU::default().build()]).map_err(OnnxError::of)?;
    if let Some(threads) = threads {
        options = options.with_intra_threads(threads).map_err(OnnxError::of)?;
    }
    options.commit_from_file(home.join(OCR_MODELS.folder).join(name)).map_err(OnnxError::of)
}

impl Found {
    /// How much a page is turned, in degrees, positive when its lines go down to the right: the middle one of its long lines. 0 when there
    /// are fewer than three.
    pub fn skew(&self, image: &Picture) -> f64 {
        let long = self.lines.iter().map(|corners| self.prepared.back(*corners, image)).filter_map(|c| {
            let (dx, dy) = (c[1].0 - c[0].0, c[1].1 - c[0].1);
            (dx > 3.0 * length(c[3], c[0]).max(1.0)).then(|| dy.atan2(dx).to_degrees())
        });
        let mut angles: Vec<f64> = long.collect();
        if angles.len() >= 3 { crate::picture::median(&mut angles) } else { 0.0 }
    }
}

/// The nearest multiple of 32, which the detection model needs.
fn in_steps(size: f64) -> usize {
    (size.trunc() / 32.0).round_ties_even() as usize * 32
}

/// Writes the colours as values from -1 to 1, one channel after the other, into an input that is `stride` wide.
fn normalize(image: &Picture, stride: usize, input: &mut [f32]) {
    let plane = input.len() / 3;
    for y in 0..image.height {
        for (x, pixel) in image.row(y).as_chunks::<3>().0.iter().enumerate() {
            for (c, value) in pixel.iter().enumerate() {
                input[c * plane + y * stride + x] = (f32::from(*value) / 255.0 - 0.5) / 0.5;
            }
        }
    }
}

/// The picture in the size and shape the detection works on.
struct Prepared {
    image: Picture,
    /// How much larger the original is, across and down.
    ratio: (f64, f64),
    /// The height of the added margin above.
    margin: usize,
}

impl Prepared {
    fn of(image: &Picture) -> Self {
        let (width, height) = (image.width as f64, image.height as f64);
        let mut scale = (LONGEST_SIDE / width.max(height)).min(1.0);
        if width.min(height) * scale < SHORTEST_SIDE && scale == 1.0 {
            scale = SHORTEST_SIDE / width.min(height);
        }
        let mut out = Self { image: image.clone(), ratio: (1.0, 1.0), margin: 0 };
        if scale != 1.0 {
            let (to_width, to_height) = (in_steps(width * scale).max(32), in_steps(height * scale).max(32));
            out.image = resize::linear(image, to_width, to_height);
            out.ratio = (width / to_width as f64, height / to_height as f64);
        }
        let (width, height) = (out.image.width, out.image.height);
        if height as f64 <= SHORTEST_SIDE || width as f64 / height as f64 > WIDEST {
            let tall = ((width as f64 / WIDEST) as usize).max(SHORTEST_SIDE as usize) * 2;
            out.margin = tall.abs_diff(height) / 2;
            let mut padded = Raster::filled(width, height + 2 * out.margin, [0; 3]);
            padded.paste(&out.image, 0, out.margin);
            out.image = padded;
        }
        out
    }

    /// Corners in this picture as corners in the original one.
    fn back(&self, corners: Corners, original: &Picture) -> Corners {
        let place = |v: f64, ratio: f64, most: usize| f64::from((v as f32 * ratio as f32).clamp(0.0, most as f32));
        corners.map(|(x, y)| (place(x, self.ratio.0, original.width), place(y - self.margin as f64, self.ratio.1, original.height)))
    }
}

/// The line cut out of the picture and made level; upright lines are turned to the left.
fn cut_out(image: &Picture, corners: &Corners) -> Option<Picture> {
    let side = |a: usize, b: usize| length(corners[a], corners[b]);
    let (width, height) = (side(0, 1).max(side(2, 3)) as usize, side(0, 3).max(side(1, 2)) as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let (w, h) = (width as f64, height as f64);
    let back = perspective_between(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)], corners)?;
    let cut = perspective(image, &back, width, height);
    Some(if h / w >= 1.5 { cut.turned_left() } else { cut })
}

fn recognize(session: &mut Session, characters: &[String], cut: &Picture) -> Result<Decoded, OnnxError> {
    let ratio = cut.width as f64 / cut.height as f64;
    let widest = ratio.max(LINE.0 as f64 / LINE.1 as f64);
    let width = (LINE.1 as f64 * widest) as usize;
    let filled = ((LINE.1 as f64 * ratio).ceil() as usize).min(width);
    let small = resize::linear(cut, filled, LINE.1);
    let mut input = vec![0f32; 3 * LINE.1 * width];
    normalize(&small, width, &mut input);
    let input = TensorRef::from_array_view(([1, 3, LINE.1, width], &*input)).map_err(OnnxError::of)?;
    let answer = session.run(ort::inputs![input]).map_err(OnnxError::of)?;
    let (shape, sure) = answer[0].try_extract_tensor::<f32>().map_err(OnnxError::of)?;
    let classes = shape.last().copied().unwrap_or(0) as usize;
    if classes == 0 || classes != characters.len() {
        return Err(OnnxError(format!("model đọc chữ trả về {classes} lớp, bảng chữ có {}", characters.len())));
    }
    Ok(rapid_text::decode(sure, classes, characters, ratio / widest))
}

/// `None` for a line that the source language cannot contain.
fn line(raw: Raw, reading: Reading) -> Option<(Line, bool)> {
    let text = raw.decoded.text;
    if reading == Reading::English && has_foreign_script(&text) {
        return None;
    }
    let bounds: Bounds = around(&raw.corners);
    let from_model = !raw.words.is_empty();
    let words = match (from_model, reading) {
        (true, Reading::English) => raw.words,
        (true, Reading::Japanese) => by_script(&text, raw.words),
        (false, Reading::English) => by_length(&text, &text.split_whitespace().collect::<Vec<_>>(), &bounds),
        (false, Reading::Japanese) => by_length(&text, &script_runs(&text), &bounds),
    };
    let corners = slanted(&bounds, &raw.corners);
    Some((Line { text, confidence: raw.decoded.confidence, bounds, corners, words }, from_model))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line as the model gives it: a column of its answer for each character, with a blank column between two.
    fn raw(text: &str) -> Raw {
        let characters: Vec<String> = [String::new()].into_iter().chain(text.chars().map(String::from)).collect();
        let classes = characters.len();
        let mut answer = Vec::new();
        for class in 1..classes {
            for sure in [class, 0] {
                answer.extend((0..classes).map(|n| if n == sure { 0.9 } else { 0.0 }));
            }
        }
        let corners = [(50.0, 50.0), (250.0, 50.0), (250.0, 70.0), (50.0, 70.0)];
        let decoded = rapid_text::decode(&answer, classes, &characters, 1.0);
        let words = decoded.words(&corners, 200.0, 20.0);
        Raw { corners, decoded, words }
    }

    #[test]
    fn only_lines_the_language_can_have_are_kept() {
        for text in ["你好世界", "Katakana カタカナ", "Hangul 한국어"] {
            assert!(line(raw(text), Reading::English).is_none(), "{text}");
            assert_eq!(line(raw(text), Reading::Japanese).expect(text).0.text, text);
        }
        let (english, from_model) = line(raw("Hello world"), Reading::English).unwrap();
        assert!(from_model && english.corners.is_none());
        assert_eq!(english.words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>(), ["Hello", "world"]);
        assert!(english.words.iter().all(|word| word.bounds[0] >= 49.0 && word.bounds[2] <= 251.0));
        let (japanese, _) = line(raw("APIの設計と機械学習"), Reading::Japanese).unwrap();
        assert_eq!(japanese.words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>(), ["API", "の設計と機械学習"]);
    }

    #[test]
    fn a_line_without_boxes_is_cut_up() {
        for (text, reading, words) in [("one two", Reading::English, ["one", "two"]), ("APIの設計", Reading::Japanese, ["API", "の設計"])] {
            let (found, from_model) = line(Raw { words: Vec::new(), ..raw(text) }, reading).unwrap();
            assert!(!from_model);
            assert_eq!(found.words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>(), words);
        }
    }
}
