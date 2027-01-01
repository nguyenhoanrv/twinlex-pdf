//! Reads text with Apple Vision, which comes with macOS.

use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSRange, NSString};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedTextObservation, VNRequest, VNRequestTextRecognitionLevel};

use super::{Bounds, Corners, Line, Reading, Word, slanted};
use crate::picture::{Picture, resize};

/// One pass over a whole page sometimes misses lines of small text, which are found when the picture is larger.
const LARGER: f64 = 1.5;
/// A line of the first pass read less surely than this is replaced when the second is surer.
const UNSURE: f64 = 0.6;
/// Two boxes show the same line when this part of one lies in the other.
const SAME_LINE: f64 = 0.3;

#[derive(Debug, thiserror::Error)]
#[error("Apple Vision không đọc được ảnh: {0}")]
pub struct VisionError(String);

/// The lines of a picture, in the order Vision gives them, those only the second pass found last.
pub fn read(image: &Picture, reading: Reading) -> Result<Vec<Line>, VisionError> {
    let mut lines = pass(image, reading)?;
    let larger = |side: usize| (side as f64 * LARGER).round_ties_even() as usize;
    let again = pass(&resize::cubic(image, larger(image.width), larger(image.height)), reading)?;
    for line in again.into_iter().map(|line| scaled(line, 1.0 / LARGER)) {
        let same = |other: &Line| share_inside(&line.bounds, &other.bounds) > SAME_LINE || share_inside(&other.bounds, &line.bounds) > SAME_LINE;
        let hits: Vec<usize> = (0..lines.len()).filter(|n| same(&lines[*n])).collect();
        match hits.as_slice() {
            [] => lines.push(line),
            [only] if lines[*only].confidence < UNSURE && line.confidence > lines[*only].confidence => lines[*only] = line,
            _ => {}
        }
    }
    Ok(lines)
}

fn scaled(line: Line, by: f64) -> Line {
    let bounds = |b: Bounds| b.map(|v| v * by);
    Line {
        bounds: bounds(line.bounds),
        corners: line.corners.map(|corners| corners.map(|(x, y)| (x * by, y * by))),
        words: line.words.into_iter().map(|word| Word { bounds: bounds(word.bounds), ..word }).collect(),
        ..line
    }
}

/// The part of the area of `a` that lies in `b`.
fn share_inside(a: &Bounds, b: &Bounds) -> f64 {
    let (width, height) = (a[2].min(b[2]) - a[0].max(b[0]), a[3].min(b[3]) - a[1].max(b[1]));
    width.max(0.0) * height.max(0.0) / ((a[2] - a[0]) * (a[3] - a[1])).max(1e-9)
}

fn pass(image: &Picture, reading: Reading) -> Result<Vec<Line>, VisionError> {
    let png = image.to_png().map_err(|e| VisionError(e.to_string()))?;
    let languages: &[&str] = match reading {
        Reading::English => &["en-US"],
        Reading::Japanese => &["ja-JP", "en-US"],
    };
    let size = (image.width as f64, image.height as f64);
    autoreleasepool(|_| {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&languages.iter().map(|code| NSString::from_str(code)).collect::<Vec<_>>()));
        let data = NSData::with_bytes(&png);
        let handler = VNImageRequestHandler::initWithData_options(VNImageRequestHandler::alloc(), &data, &NSDictionary::new());
        let as_request: &VNRequest = &request;
        handler.performRequests_error(&NSArray::from_slice(&[as_request])).map_err(|e| VisionError(e.localizedDescription().to_string()))?;
        let results = request.results().map(|found| found.to_vec()).unwrap_or_default();
        Ok(results.iter().filter_map(|found| line(found, size)).collect())
    })
}

fn line(found: &Retained<VNRecognizedTextObservation>, size: (f64, f64)) -> Option<Line> {
    let best = found.topCandidates(1).firstObject()?;
    let string = best.string();
    let text = string.to_string();
    if text.trim().is_empty() {
        return None;
    }
    // SAFETY: these only read values of a finished observation.
    let (rect, points) = unsafe { (found.boundingBox(), [found.topLeft(), found.topRight(), found.bottomRight(), found.bottomLeft()]) };
    let bounds = pixels(&rect, size);
    let corners: Corners = points.map(|CGPoint { x, y }| (x * size.0, (1.0 - y) * size.1));
    let characters = text.chars().count().max(1) as f64;
    let word = |(start, word): (usize, &str)| {
        // Vision counts in units of UTF-16
        let range = NSRange::new(text[..start].encode_utf16().count(), word.encode_utf16().count());
        // SAFETY: the range lies inside the string it was counted in.
        let own = unsafe { best.boundingBoxForRange_error(range) }.ok().map(|found| pixels(&unsafe { found.boundingBox() }, size));
        let bounds = own.unwrap_or_else(|| {
            let (before, length) = (text[..start].chars().count() as f64, word.chars().count() as f64);
            let share = (bounds[2] - bounds[0]) / characters;
            [bounds[0] + before * share, bounds[1], bounds[0] + (before + length) * share, bounds[3]]
        });
        Word { text: word.to_owned(), bounds }
    };
    let words = text.split_whitespace().map(|part| (part.as_ptr() as usize - text.as_ptr() as usize, part)).map(word).collect();
    Some(Line { confidence: f64::from(best.confidence()), bounds, corners: slanted(&bounds, &corners), words, text })
}

/// Vision counts from the lower left corner, in parts of the picture's sides.
fn pixels(rect: &CGRect, (width, height): (f64, f64)) -> Bounds {
    let (x, y) = (rect.origin.x * width, (1.0 - rect.origin.y - rect.size.height) * height);
    [x, y, x + rect.size.width * width, y + rect.size.height * height]
}
