//! Text in pictures: reading it with PP-OCRv6, and the OpenCV functions Twinlex uses to measure and remove it.

use anyhow::{Context as _, Result, anyhow, bail};
use cv_core::{BorderType, Mat, MatLike as _, Point, Scalar, Size};
use cv_imgproc as cv;
use oar_ocr::oarocr::{CropStrategy, DbGeometry, OAROCRBuilder};
use oar_ocr::predictors::{TextDetectionConfig, TextRecognitionConfig};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

/// The settings RapidOCR has in Twinlex: no angle classifier, lines one at a time. `scan` pages keep the default unclip ratio.
pub fn read(models: &Path, out: &Path, pictures: &[&str]) -> Result<()> {
    let recognition = models.join("PP-OCRv6_rec_small.onnx");
    let environment = ort::init().build().map_err(|e| anyhow!("{e}"))?;
    oar_ocr::core::inference::set_ort_environment(environment.clone()).map_err(|e| anyhow!("{e}"))?;
    let session = ort::session::Session::builder(&environment).and_then(|mut b| b.commit_from_file(&recognition)).map_err(|e| anyhow!("{e}"))?;
    // the characters are stored inside the model
    let characters = session.metadata().map_err(|e| anyhow!("{e}"))?.custom("character").context("no characters in the model")?;
    drop(session);
    let mut all = serde_json::Map::new();
    for picture in pictures {
        let name = Path::new(picture).file_stem().context("name")?.to_string_lossy().into_owned();
        let detection = TextDetectionConfig {
            score_threshold: 0.3,
            box_threshold: 0.5,
            unclip_ratio: if name.contains("scan") { 1.6 } else { 1.8 },
            max_candidates: 1000,
            limit_side_len: Some(736),
            limit_type: Some(oar_ocr::processors::LimitType::Min),
            max_side_len: Some(2000),
        };
        let began = Instant::now();
        let engine = OAROCRBuilder::new(models.join("PP-OCRv6_det_small.onnx"), recognition.clone(), "")
            .character_dict_content(characters.clone())
            .text_detection_config(detection)
            .text_recognition_config(TextRecognitionConfig { score_threshold: 0.5, ..Default::default() })
            .db_geometry(DbGeometry::OpenCv)
            .crop_strategy(CropStrategy::PerspectiveCubic)
            .region_batch_size(1)
            .return_word_box(true)
            .build()
            .map_err(|e| anyhow!("{e}"))?;
        let load_ms = began.elapsed().as_secs_f64() * 1e3;
        let image = image::open(picture)?.to_rgb8();
        let began = Instant::now();
        let pages = engine.predict(&[image]).map_err(|e| anyhow!("{e}"))?;
        let read_ms = began.elapsed().as_secs_f64() * 1e3;
        let points = |b: &oar_ocr::processors::BoundingBox| b.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
        let lines: Vec<Value> = pages[0]
            .text_regions
            .iter()
            .map(|r| {
                json!({
                    "text": r.text.as_deref(), "score": r.confidence, "box": points(r.dt_poly.as_ref().unwrap_or(&r.bounding_box)),
                    "words": r.word_boxes.iter().flatten().map(points).collect::<Vec<_>>(),
                })
            })
            .collect();
        println!("{name}: {} lines, loading {load_ms:.0} ms, reading {read_ms:.0} ms", lines.len());
        all.insert(name, json!({"lines": lines, "read_ms": read_ms, "load_ms": load_ms}));
    }
    std::fs::write(out, serde_json::to_vec(&all)?)?;
    Ok(())
}

// ---- OpenCV calls ----

fn err(error: cv_core::Error) -> anyhow::Error {
    anyhow!("{error:?}")
}

struct Recorded<'a> {
    folder: &'a Path,
    call: &'a Value,
}

impl Recorded<'_> {
    fn load(&self, value: &Value) -> Result<Mat> {
        let bytes = std::fs::read(self.folder.join("calls").join(value["file"].as_str().context("not a picture")?))?;
        let shape: Vec<i32> = value["shape"].as_array().context("shape")?.iter().map(|v| v.as_i64().unwrap_or(0) as i32).collect();
        let (rows, cols, channels) = match shape[..] {
            [rows, cols] => (rows, cols, 1),
            [rows, cols, channels] => (rows, cols, channels),
            _ => bail!("shape {shape:?}"),
        };
        match value["type"].as_str() {
            Some("uint8") => Mat::from_vec(rows, cols, channels, &bytes),
            Some("int32") => Mat::from_vec(rows, cols, channels, &numbers(&bytes, i32::from_le_bytes)),
            Some("float32") => Mat::from_vec(rows, cols, channels, &numbers(&bytes, f32::from_le_bytes)),
            Some("float64") => Mat::from_vec(rows, cols, channels, &numbers(&bytes, f64::from_le_bytes)),
            other => bail!("type {other:?}"),
        }
        .map_err(err)
    }
    fn mat(&self, index: usize) -> Result<Mat> {
        self.load(&self.call["args"][index])
    }
    fn number(&self, index: usize) -> f64 {
        self.call["args"][index].as_f64().unwrap_or_default()
    }
    fn option(&self, name: &str) -> f64 {
        self.call["options"][name].as_f64().unwrap_or_default()
    }
    fn pair(&self, index: usize) -> (f64, f64) {
        let pair = &self.call["args"][index];
        (pair[0].as_f64().unwrap_or_default(), pair[1].as_f64().unwrap_or_default())
    }
    fn size(&self, index: usize) -> Size {
        let (w, h) = self.pair(index);
        Size::new(w as i32, h as i32)
    }
    fn point(&self, index: usize) -> Point {
        let (x, y) = self.pair(index);
        Point::new(x as i32, y as i32)
    }
}

fn numbers<const N: usize, T>(bytes: &[u8], read: fn([u8; N]) -> T) -> Vec<T> {
    bytes.chunks_exact(N).map(|b| read(b.try_into().expect("size"))).collect()
}

fn values(mat: &Mat) -> Result<Vec<f64>> {
    let (rows, cols, channels) = (mat.rows(), mat.cols(), mat.channels());
    let mut all = Vec::with_capacity((rows * cols * channels) as usize);
    for y in 0..rows {
        for x in 0..cols {
            for c in 0..channels {
                all.push(mat.at_f64(y, x, c).map_err(err)?);
            }
        }
    }
    Ok(all)
}

/// Runs every recorded call again and says how far the results are from OpenCV's.
pub fn repeat(folder: &Path) -> Result<()> {
    let calls: Vec<Value> = serde_json::from_slice(&std::fs::read(folder.join("calls.json"))?)?;
    // name → calls, values, values that differ, largest difference, ms of Rust, ms of OpenCV, sum of differences
    let mut totals: BTreeMap<String, (usize, usize, usize, f64, f64, f64, f64)> = BTreeMap::new();
    for (number, call) in calls.iter().enumerate() {
        let name = call["name"].as_str().context("name")?;
        let r = Recorded { folder, call };
        let answers = run(name, &r).with_context(|| name.to_owned())?;
        for (way, got, ms) in answers {
            if name == "inpaint" {
                let bytes: Vec<u8> = got.iter().map(|v| *v as u8).collect();
                std::fs::write(folder.join(format!("inpaint-{number}.rgb")), bytes)?;
            }
            let expected: Vec<f64> = match &call["result"] {
                v if v["file"].is_string() => values(&r.load(v)?)?,
                Value::Array(list) => list.iter().filter_map(Value::as_f64).collect(),
                other => bail!("result {other}"),
            };
            let total = totals.entry(format!("{name} ({way})")).or_default();
            total.0 += 1;
            total.1 += expected.len();
            if expected.len() != got.len() {
                println!("{name} ({way}): {} values instead of {}", got.len(), expected.len());
                total.3 = f64::INFINITY;
            }
            for (a, b) in expected.iter().zip(&got) {
                let gap = (a - b).abs();
                if gap > 1e-6 {
                    total.2 += 1;
                    total.3 = total.3.max(gap);
                    total.6 += gap;
                }
            }
            total.4 += ms;
            total.5 += call["ms"].as_f64().unwrap_or_default();
        }
    }
    println!("{:<38}{:>6}{:>11}{:>11}{:>12}{:>12}{:>11}{:>11}", "function (way)", "calls", "values", "differ", "largest", "mean gap", "Rust ms", "OpenCV ms");
    for (name, (calls, values, differ, largest, rust, opencv, sum)) in totals {
        let mean = if differ == 0 { 0.0 } else { sum / differ as f64 };
        println!("{name:<38}{calls:>6}{values:>11}{differ:>11}{largest:>12.5}{mean:>12.5}{rust:>11.2}{opencv:>11.2}");
    }
    Ok(())
}

type Answer = (&'static str, Vec<f64>, f64);

fn run(name: &str, r: &Recorded<'_>) -> Result<Vec<Answer>> {
    let timed = |way: &'static str, work: &mut dyn FnMut() -> Result<Mat>| -> Result<Answer> {
        let began = Instant::now();
        let mat = work()?;
        let ms = began.elapsed().as_secs_f64() * 1e3;
        Ok((way, values(&mat)?, ms))
    };
    let center = Point::new(-1, -1);
    Ok(match name {
            "medianBlur" => {
                let source = r.mat(0)?;
                vec![timed("crate", &mut || cv::median_blur(&source, r.number(1) as i32).map_err(err))?]
            }
            "GaussianBlur" => {
                let source = r.mat(0)?;
                let sigma = r.number(2);
                vec![timed("crate", &mut || cv::gaussian_blur(&source, r.size(1), sigma, sigma, BorderType::Reflect101).map_err(err))?]
            }
            "resize" => {
                let source = r.mat(0)?;
                if r.option("interpolation") != 3.0 {
                    bail!("only INTER_AREA is repeated");
                }
                vec![timed("crate", &mut || cv::resize(&source, r.size(1), 0.0, 0.0, cv::Interpolation::Area).map_err(err))?]
            }
            "dilate" => {
                let (source, kernel) = (r.mat(0)?, r.mat(1)?);
                vec![timed("crate", &mut || cv::dilate(&source, &kernel, center, 1, BorderType::Constant).map_err(err))?]
            }
            "morphologyEx" => {
                let (source, kernel) = (r.mat(0)?, r.mat(2)?);
                vec![timed("crate", &mut || cv::morphology_ex(&source, cv::MorphType::Open, &kernel, center, 1, BorderType::Constant).map_err(err))?]
            }
            "absdiff" => {
                let (a, b) = (r.mat(0)?, r.mat(1)?);
                vec![timed("crate", &mut || cv_core::absdiff(&a, &b).map_err(err))?]
            }
            "floodFill" => {
                let (source, mask) = (r.mat(0)?, r.mat(1)?);
                let tolerance = r.pair(4).0 as i32;
                vec![timed("own code", &mut || flood(&source, &mask, r.point(2), tolerance))?]
            }
            "distanceTransform" => {
                let source = r.mat(0)?;
                vec![
                    timed("crate, exact distance", &mut || cv::distance_transform(&source, cv::DistanceMetric::L2).map_err(err))?,
                    timed("own code", &mut || distance_5x5(&source))?,
                ]
            }
            "HoughLinesP" => {
                let source = r.mat(0)?;
                let (threshold, length, gap) = (r.option("threshold") as i32, r.option("minLineLength"), r.option("maxLineGap"));
                vec![timed("crate", &mut || {
                    let found = cv::hough::hough_lines_p(&source, r.number(1), r.number(2), threshold, length, gap, usize::MAX).map_err(err)?;
                    let flat: Vec<i32> = found.iter().flat_map(|s| [s.a.x, s.a.y, s.b.x, s.b.y]).collect();
                    Mat::from_vec(found.len() as i32, 4, 1, &flat).map_err(err)
                })?]
            }
            "inpaint" => {
                let (source, mask) = (r.mat(0)?, r.mat(1)?);
                vec![timed("crate", &mut || cv_photo::inpaint(&source, &mask, r.number(2), cv_photo::InpaintMethod::Telea).map_err(err))?]
            }
            "line" => {
                let (a, b) = (r.point(1), r.point(2));
                let before = r.mat(0)?;
                vec![timed("crate", &mut || {
                    let mut drawn = Mat::copy_from(&before).map_err(err)?;
                    cv::line(&mut drawn, a, b, Scalar::all(r.number(3)), r.number(4) as i32).map_err(err)?;
                    Ok(drawn)
                })?]
            }
            "fillConvexPoly" => {
                let (before, corners) = (r.mat(0)?, values(&r.mat(1)?)?);
                let corners: Vec<Point> = corners.chunks(2).map(|p| Point::new(p[0] as i32, p[1] as i32)).collect();
                vec![timed("crate", &mut || {
                    let mut drawn = Mat::copy_from(&before).map_err(err)?;
                    cv::fill_convex_poly(&mut drawn, &corners, Scalar::all(r.number(2))).map_err(err)?;
                    Ok(drawn)
                })?]
            }
            "warpAffine" => {
                let (source, matrix) = (r.mat(0)?, values(&r.mat(1)?)?);
                let cubic = r.option("flags") == 2.0;
                let way = if cubic { "own code, cubic" } else { "own code, nearest" };
                vec![timed(way, &mut || warp(&source, &matrix, r.size(2), cubic))?]
            }
            "getRotationMatrix2D" => {
                let ((x, y), angle, scale) = (r.pair(0), r.number(1).to_radians(), r.number(2));
                let (a, b) = (scale * angle.cos(), scale * angle.sin());
                vec![("own code", vec![a, b, (1.0 - a) * x - b * y, -b, a, b * x + (1.0 - a) * y], 0.0)]
            }
            "invertAffineTransform" => vec![("own code", inverse(&values(&r.mat(0)?)?).to_vec(), 0.0)],
            "transform" => {
                let (points, m) = (values(&r.mat(0)?)?, values(&r.mat(1)?)?);
                let moved = points.chunks(2).flat_map(|p| [m[0] * p[0] + m[1] * p[1] + m[2], m[3] * p[0] + m[4] * p[1] + m[5]]).collect();
                vec![("own code", moved, 0.0)]
            }
            "boundingRect" => {
                let mask = r.mat(0)?;
                let (cols, all) = (mask.cols() as usize, values(&mask)?);
                let places = || all.iter().enumerate().filter(|(_, v)| **v != 0.0).map(|(i, _)| (i % cols, i / cols));
                let (x0, x1) = (places().map(|p| p.0).min().unwrap_or(0), places().map(|p| p.0).max().unwrap_or(0));
                let (y0, y1) = (places().map(|p| p.1).min().unwrap_or(0), places().map(|p| p.1).max().unwrap_or(0));
                vec![("own code", [x0, y0, x1 + 1 - x0, y1 + 1 - y0].map(|v| v as f64).to_vec(), 0.0)]
            }
            other => bail!("{other} is not repeated"),
        })
}

/// `floodFill` with FLOODFILL_MASK_ONLY | FLOODFILL_FIXED_RANGE and 4 neighbours: marks with 255 in the mask, which is one pixel
/// larger on every side and whose marked pixels stop the filling.
fn flood(image: &Mat, mask: &Mat, seed: Point, tolerance: i32) -> Result<Mat> {
    let (w, h) = (image.cols() as usize, image.rows() as usize);
    let (pixels, mut marks) = (image.as_bytes(), mask.as_bytes().to_vec());
    let start: [u8; 3] = pixels[(seed.y as usize * w + seed.x as usize) * 3..][..3].try_into()?;
    let close = |x: usize, y: usize| (0..3).all(|c| i32::from(pixels[(y * w + x) * 3 + c].abs_diff(start[c])) <= tolerance);
    let mut waiting = vec![(seed.x as usize, seed.y as usize)];
    while let Some((x, y)) = waiting.pop() {
        let mark = &mut marks[(y + 1) * (w + 2) + x + 1];
        if *mark != 0 || !close(x, y) {
            continue;
        }
        *mark = 255;
        if x > 0 {
            waiting.push((x - 1, y));
        }
        if y > 0 {
            waiting.push((x, y - 1));
        }
        if x + 1 < w {
            waiting.push((x + 1, y));
        }
        if y + 1 < h {
            waiting.push((x, y + 1));
        }
    }
    Mat::from_vec(h as i32 + 2, w as i32 + 2, 1, &marks).map_err(err)
}

/// `distanceTransform(DIST_L2, 5)`: two passes with the steps 1, 1.4 and 2.1969 in 16-bit fixed point.
fn distance_5x5(source: &Mat) -> Result<Mat> {
    const STEPS: [(i32, i32, i64); 8] =
        [(-1, -2, 143_976), (1, -2, 143_976), (-2, -1, 143_976), (-1, -1, 91_750), (0, -1, 65_536), (1, -1, 91_750), (2, -1, 143_976), (-1, 0, 65_536)];
    let (w, h) = (source.cols(), source.rows());
    let pixels = source.as_bytes();
    let far = i64::from(i32::MAX);
    let mut places = vec![far; (w * h) as usize];
    for (sign, backwards) in [(1, false), (-1, true)] {
        for n in 0..w * h {
            let n = if backwards { w * h - 1 - n } else { n };
            let (x, y) = (n % w, n / w);
            if pixels[n as usize] == 0 {
                places[n as usize] = 0;
                continue;
            }
            for (dx, dy, step) in STEPS {
                let (nx, ny) = (x + sign * dx, y + sign * dy);
                if (0..w).contains(&nx) && (0..h).contains(&ny) {
                    places[n as usize] = places[n as usize].min(places[(ny * w + nx) as usize] + step);
                }
            }
        }
    }
    let out: Vec<f32> = places.iter().map(|v| *v as f32 / 65_536.0).collect();
    Mat::from_vec(h, w, 1, &out).map_err(err)
}

fn inverse(m: &[f64]) -> [f64; 6] {
    let d = 1.0 / (m[0] * m[4] - m[1] * m[3]);
    let (a, b, c, e) = (m[4] * d, -m[1] * d, -m[3] * d, m[0] * d);
    [a, b, -a * m[2] - b * m[5], c, e, -c * m[2] - e * m[5]]
}

/// `warpAffine` in steps of 1/32 pixel: INTER_CUBIC with BORDER_REPLICATE, or INTER_NEAREST with a black border.
fn warp(source: &Mat, matrix: &[f64], size: Size, cubic: bool) -> Result<Mat> {
    let m = inverse(matrix);
    let (w, h, channels) = (source.cols() as i64, source.rows() as i64, source.channels() as usize);
    let pixels = source.as_bytes();
    let weights = |t: f64| -> [f64; 4] {
        const A: f64 = -0.75;
        let near = |x: f64| ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0;
        let first = ((A * (t + 1.0) - 5.0 * A) * (t + 1.0) + 8.0 * A) * (t + 1.0) - 4.0 * A;
        let (second, third) = (near(t), near(1.0 - t));
        [first, second, third, 1.0 - first - second - third]
    };
    let mut out = Vec::with_capacity((size.width * size.height) as usize * channels);
    for y in 0..size.height {
        for x in 0..size.width {
            let (x, y) = (f64::from(x), f64::from(y));
            // OpenCV adds the two rounded halves of each coordinate, in 1/1024 pixel
            let at = |a: f64, b: f64, c: f64, half: i64| (((b * y + c) * 1024.0).round_ties_even() as i64 + (a * x * 1024.0).round_ties_even() as i64 + half) >> if cubic { 5 } else { 10 };
            let half = if cubic { 16 } else { 512 };
            let (sx, sy) = (at(m[0], m[1], m[2], half), at(m[3], m[4], m[5], half));
            if !cubic {
                let inside = (0..w).contains(&sx) && (0..h).contains(&sy);
                out.extend((0..channels).map(|c| if inside { pixels[(sy * w + sx) as usize * channels + c] } else { 0 }));
                continue;
            }
            let (wx, wy) = (weights((sx & 31) as f64 / 32.0), weights((sy & 31) as f64 / 32.0));
            for c in 0..channels {
                let mut sum = 0.0;
                for (j, wy) in (-1..3).zip(wy) {
                    for (i, wx) in (-1..3).zip(wx) {
                        let (px, py) = (((sx >> 5) + i).clamp(0, w - 1), ((sy >> 5) + j).clamp(0, h - 1));
                        sum += wx * wy * f64::from(pixels[(py * w + px) as usize * channels + c]);
                    }
                }
                out.push(sum.round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    Mat::from_vec(size.height, size.width, channels as i32, &out).map_err(err)
}
