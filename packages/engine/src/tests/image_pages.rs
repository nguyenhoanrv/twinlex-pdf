//! Slides, figures and hidden text, on pictures drawn here whose lines are known: nothing has to be read.

use std::collections::HashMap;
use std::sync::Arc;

use mupdf::pdf::PdfDocument;
use mupdf::{Point, Rect, Size};
use serde_json::json;

use super::models::{Script, echo, error};
use super::support::{put, reopened, text_of};
use crate::drawing::{Canvas, Face, Faces, PageText, Run};
use crate::image_page::figures;
use crate::image_page::layout::{Align, Block, Kind, Style};
use crate::image_page::place::words;
use crate::image_page::render::{Outputs, Rendering};
use crate::image_page::slanted::{self, Texts};
use crate::image_page::translate::{Context, PageTranslator, join_caches};
use crate::ocr::{Bounds, Line, Word, around, slanted as slanted_corners};
use crate::pdf_store;
use crate::picture::Picture;
use crate::picture::page::{PagePicture, draw_at, page_picture, to_image};
use crate::scan::hidden_text::HiddenText;
use crate::former_paragraphs::FormerParagraphs;
use crate::translator::{Former, Setup, Translator};
use crate::llm::LlmError;
use crate::memory::{Memory, source_key};

const SANS: Face = Face { is_serif: false, is_bold: false };
const BLACK: [f32; 3] = [0.0; 3];
const BLUE: [f32; 3] = [0.1, 0.2, 0.5];
const SIZE: Size = Size { width: 480.0, height: 330.0 };
/// Pixels in a point.
const SCALE: f64 = 300.0 / 72.0;

fn document(draw: impl FnOnce(&mut Canvas<'_>)) -> PdfDocument {
    let (mut document, faces) = (pdf_store::new(), Faces::load().unwrap());
    document.new_page(SIZE).unwrap();
    let mut page = document.load_pdf_page(0).unwrap();
    let mut canvas = Canvas::new(&mut document, &mut page, &faces).unwrap();
    draw(&mut canvas);
    canvas.commit().unwrap();
    document
}

fn picture_of(document: &PdfDocument) -> Picture {
    draw_at(&reopened(document).load_page(0).unwrap(), 300.0).unwrap()
}

/// A page that is a picture of `document`'s first one.
fn photographed(document: &PdfDocument) -> PdfDocument {
    let image = to_image(&picture_of(document)).unwrap();
    self::document(|canvas| canvas.image(&image, &Rect::new(0.0, 0.0, SIZE.width, SIZE.height)).unwrap())
}

/// The line as an engine would read it, with its words.
fn line_of(run: &Run) -> Line {
    let faces = Faces::load().unwrap();
    let width = |text: &str| f64::from(faces.width(run.face, text, run.size));
    let (sin, cos) = f64::from(run.angle).sin_cos();
    let (high, low) = (0.78 * f64::from(run.size), 0.22 * f64::from(run.size));
    let corners = |left: f64, right: f64| {
        [(left, -high), (right, -high), (right, low), (left, low)]
            .map(|(x, y)| ((f64::from(run.at.x) + x * cos - y * sin) * SCALE, (f64::from(run.at.y) + x * sin + y * cos) * SCALE))
    };
    let mut words = Vec::new();
    for word in run.text.split_whitespace() {
        let left = width(&run.text[..word.as_ptr() as usize - run.text.as_ptr() as usize]);
        words.push(Word { text: word.into(), bounds: around(&corners(left, left + width(word))) });
    }
    let whole = corners(0.0, width(&run.text));
    let bounds: Bounds = around(&whole);
    Line { text: run.text.clone(), confidence: 1.0, bounds, corners: slanted_corners(&bounds, &whole), words }
}

fn read(document: &PdfDocument, runs: &[Run]) -> (PagePicture, Texts) {
    let picture = page_picture(&reopened(document), 0).unwrap();
    let texts = slanted::texts(&picture, &runs.iter().map(line_of).collect::<Vec<_>>()).unwrap();
    (picture, texts)
}

/// The page with the texts of `outputs`, which are named by the text they translate.
fn redrawn(document: &mut PdfDocument, picture: &PagePicture, texts: &Texts, outputs: &[(&str, &str)]) -> Rendering {
    let outputs: HashMap<&str, &str> = outputs.iter().copied().collect();
    let outputs: Outputs = texts.blocks().filter_map(|block| Some((block.id, (*outputs.get(block.text.as_str())?).to_owned()))).collect();
    let faces = Faces::load().unwrap();
    let rendering = slanted::render(0, picture, texts, &outputs, &faces);
    let mut page = document.load_pdf_page(0).unwrap();
    rendering.commit(document, &mut page, &faces).unwrap();
    rendering
}

fn distance(pixel: &[u8], [red, green, blue]: [f32; 3]) -> f32 {
    pixel.iter().zip([blue, green, red]).map(|(a, b)| (f32::from(*a) - 255.0 * b).abs()).fold(0.0, f32::max)
}

#[test]
fn a_slide_is_painted_over_and_written_again() {
    let (button, white) = ([0.1, 0.3, 0.6], [1.0; 3]);
    let runs = [
        Run::new("Quarterly revenue report for all regions", Point::new(40.0, 50.0), 20.0, SANS, BLUE),
        Run::new("Start here", Point::new(70.0, 127.0), 14.0, Face { is_bold: true, ..SANS }, white),
        Run::new("42 %", Point::new(300.0, 250.0), 14.0, SANS, BLACK),
    ];
    let source = document(|canvas| {
        canvas.fill(&Rect::new(0.0, 0.0, SIZE.width, SIZE.height), [0.96, 0.96, 0.92]);
        canvas.fill(&Rect::new(50.0, 100.0, 200.0, 145.0), button);
        runs.iter().for_each(|run| canvas.text(run).unwrap());
    });
    let mut slide = photographed(&source);
    let (picture, texts) = read(&slide, &runs);
    let find = |text: &str| texts.blocks().find(|block| block.text == text).unwrap_or_else(|| panic!("{text}"));
    let (title, start) = (find(&runs[0].text), find("Start here"));
    assert!((title.style.size / SCALE - 20.0).abs() < 1.0 && (start.style.size / SCALE - 14.0).abs() < 1.0);
    assert!(!title.style.face.is_bold && start.style.face.is_bold);
    assert!(!find("42 %").translate, "a number has nothing to translate");

    let rendering = redrawn(&mut slide, &picture, &texts, &[(&runs[0].text, "Doanh thu quý"), ("Start here", "Bắt đầu tại đây")]);
    assert_eq!(rendering.warnings, Vec::<serde_json::Value>::new());
    assert_eq!(text_of(&slide, 0), ["Bắt đầu tại đây", "Doanh thu quý"]);
    let spans = PageText::read(&reopened(&slide).load_page(0).unwrap()).unwrap();
    let span = spans.spans().find(|span| span.text.contains("Bắt")).unwrap();
    assert!(span.color.iter().all(|part| *part > 0.9), "white on the button: {:?}", span.color);

    let after = picture_of(&slide);
    let at = |x: f64, y: f64| after.at((x * SCALE) as usize, (y * SCALE) as usize).to_vec();
    for x in (40..150).chain(300..440).step_by(4) {
        for y in [38.0, 42.0, 46.0, 50.0] {
            assert!(distance(&at(f64::from(x), y), [0.96, 0.96, 0.92]) < 12.0, "the old title shows at {x}, {y}");
        }
    }
    assert!(distance(&at(55.0, 105.0), button) < 12.0 && distance(&at(195.0, 140.0), button) < 12.0, "the button stays");
    assert!(after.crop(1250, 1000, 1350, 1060).data.iter().any(|v| *v < 100), "so does the number");
}

/// Only the marks around bold words are ours: everything else between `<` and `>` is text.
#[test]
fn signs_of_comparison_and_tags_in_a_text_are_drawn() {
    let outputs = [
        ("Latency and throughput", "Độ trễ < 5 ms và thông lượng > 300"),
        ("Use the tag <main> here", "Dùng <b>thẻ</b> <main> ở đây"),
        ("The tag <b> makes text bold", "Thẻ <b> làm chữ đậm"),
        ("x<y and y>z", "x<y and y>z"),
    ];
    let runs: Vec<Run> = (0..).zip(outputs).map(|(n, (text, _))| Run::new(text, Point::new(40.0, 50.0 + 60.0 * n as f32), 16.0, SANS, BLACK)).collect();
    let mut slide = photographed(&document(|canvas| {
        canvas.fill(&Rect::new(0.0, 0.0, SIZE.width, SIZE.height), [1.0; 3]);
        runs.iter().for_each(|run| canvas.text(run).unwrap());
    }));
    let (picture, texts) = read(&slide, &runs);
    redrawn(&mut slide, &picture, &texts, &outputs);
    assert_eq!(text_of(&slide, 0), ["Dùng thẻ<main> ở đây", "Thẻ <b> làm chữ đậm", "Độ trễ < 5 ms và thông lượng > 300"]);
    let page = PageText::read(&reopened(&slide).load_page(0).unwrap()).unwrap();
    let bold: Vec<&str> = page.spans().filter(|span| span.font.contains("Bold")).map(|span| span.text.trim()).collect();
    assert_eq!(bold, ["thẻ"]);
}

/// What no font has must not become an empty box: the old text stays, and is said to. The unit tests have only the Noto fonts.
#[test]
fn a_text_with_a_character_no_font_has_leaves_the_old_one() {
    let texts = ["Latency below the limit", "Nothing special here"];
    let angle = 0.6f32;
    let runs = [
        Run::new(texts[0], Point::new(40.0, 50.0), 16.0, SANS, BLACK),
        Run::new(texts[1], Point::new(40.0, 100.0), 16.0, SANS, BLACK),
        Run { angle, ..Run::new("along the arrow", Point::new(200.0, 150.0), 12.0, SANS, BLACK) },
    ];
    let mut slide = photographed(&document(|canvas| {
        canvas.fill(&Rect::new(0.0, 0.0, SIZE.width, SIZE.height), [1.0; 3]);
        runs.iter().for_each(|run| canvas.text(run).unwrap());
    }));
    let before = picture_of(&slide);
    let (picture, read) = read(&slide, &runs);
    let outputs = [(texts[0], "Độ trễ ≤ 200 ms"), (texts[1], "Không có gì\u{FE0F}"), ("along the arrow", "theo → này")];
    let rendering = redrawn(&mut slide, &picture, &read, &outputs);
    assert_eq!(text_of(&slide, 0), ["Không có gì"]);
    assert_eq!(rendering.refused.len(), 2);
    let kinds = rendering.warnings.iter().map(|warning| warning["type"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(kinds, ["missing_character"; 2], "{:?}", rendering.warnings);
    let after = picture_of(&slide);
    let part = |image: &Picture, [x0, y0, x1, y1]: [f64; 4]| {
        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| (v * SCALE) as usize);
        image.crop(x0, y0, x1, y1).data
    };
    for place in [[30.0, 30.0, 300.0, 60.0], [190.0, 130.0, 320.0, 230.0]] {
        assert_eq!(part(&after, place), part(&before, place), "the old text is still there");
    }
}

/// Two arrows with a label along each.
#[test]
fn a_label_along_an_arrow_keeps_its_slope_and_the_arrow() {
    let (start, ends) = ((180.0f32, 165.0f32), [(330.0f32, 48.0f32), (330.0, 282.0)]);
    let labels = ["most popular videos", "other videos"];
    let runs: Vec<Run> = labels
        .iter()
        .zip(ends)
        .map(|(text, end)| {
            let angle = (end.1 - start.1).atan2(end.0 - start.0);
            let along = if angle < 0.0 { 25.0 } else { 45.0 };
            let at = Point::new(start.0 + along * angle.cos() + 5.0 * angle.sin(), start.1 + along * angle.sin() - 5.0 * angle.cos());
            Run { angle, ..Run::new(*text, at, 12.0, SANS, BLACK) }
        })
        .collect();
    let on_arrow = |end: (f32, f32), t: f32| Point::new(start.0 + t * (end.0 - start.0), start.1 + t * (end.1 - start.1));
    let source = document(|canvas| {
        for end in ends {
            canvas.dots(&(0..600).map(|n| on_arrow(end, n as f32 / 600.0)).collect::<Vec<_>>(), 0.6, [0.2, 0.4, 0.6]);
        }
        runs.iter().for_each(|run| canvas.text(run).unwrap());
    });
    let mut slide = photographed(&source);
    let (picture, texts) = read(&slide, &runs);
    redrawn(&mut slide, &picture, &texts, &[(labels[0], "video được xem nhiều"), (labels[1], "video khác")]);
    let text = PageText::read(&reopened(&slide).load_page(0).unwrap()).unwrap();
    for (text_of_label, run) in ["video được xem nhiều", "video khác"].iter().zip(&runs) {
        let line = text.lines.iter().find(|line| line.text().trim() == *text_of_label).unwrap_or_else(|| panic!("{text_of_label}"));
        assert!((line.direction.y.atan2(line.direction.x) - run.angle).abs() < 0.03, "{:?}", line.direction);
        assert!((9.0..=14.0).contains(&line.spans[0].size), "{}", line.spans[0].size);
    }
    let after = picture_of(&slide);
    for (end, n) in ends.iter().flat_map(|end| (3..57).map(move |n| (*end, n))) {
        let at = on_arrow(end, n as f32 / 60.0);
        let (x, y) = ((f64::from(at.x) * SCALE) as usize, (f64::from(at.y) * SCALE) as usize);
        let is_there = (y - 3..y + 4).any(|y| (x - 3..x + 4).any(|x| distance(after.at(x, y), [0.2, 0.4, 0.6]) < 80.0));
        assert!(is_there, "the arrow is gone at {at:?}");
    }
}

#[test]
fn figures_are_told_from_logos_and_from_pictures_under_text() {
    let image = to_image(&Picture::new(40, 40, 3)).unwrap();
    let mut pdf = document(|canvas| {
        for area in [Rect::new(20.0, 100.0, 220.0, 220.0), Rect::new(20.0, 20.0, 120.0, 44.0), Rect::new(250.0, 100.0, 450.0, 220.0)] {
            canvas.image(&image, &area).unwrap();
        }
    });
    put(&mut pdf, 0, &[(260.0, 150.0, 11.0, "The labels of this one are text of the page")]);
    let areas = |pdf: &PdfDocument| figures::find(&reopened(pdf), [0]).unwrap().iter().map(|figure| figure.area.x0).collect::<Vec<_>>();
    assert_eq!(areas(&pdf), [20.0]);
    pdf.load_pdf_page(0).unwrap().set_rotation(90).unwrap();
    assert!(areas(&pdf).is_empty(), "a page shown turned");
}

#[test]
fn hidden_text_is_found_where_it_was_read() {
    let run = Run::new("Kết quả of the API", Point::new(60.0, 80.0), 12.0, SANS, BLACK);
    let mut pdf = document(|canvas| canvas.fill(&Rect::new(10.0, 10.0, 20.0, 20.0), BLUE));
    let before = picture_of(&pdf);
    let picture = page_picture(&reopened(&pdf), 0).unwrap();
    for is_by_word in [false, true] {
        let mut page = pdf.load_pdf_page(0).unwrap();
        // no fonts to download are needed for Latin letters
        let mut text = HiddenText::load(tempfile::tempdir().unwrap().path()).unwrap();
        let write = if is_by_word { HiddenText::write_words } else { HiddenText::write_lines };
        write(&mut text, &mut pdf, &mut page, &picture, &[line_of(&run)]).unwrap();
    }
    assert_eq!(text_of(&pdf, 0), [run.text.as_str(); 2]);
    let text = PageText::read(&reopened(&pdf).load_page(0).unwrap()).unwrap();
    assert!(text.lines.iter().all(|line| (line.spans[0].origin.x - 60.0).abs() < 1.0 && (line.spans[0].origin.y - 80.0).abs() < 2.0));
    assert_eq!(picture_of(&pdf).data, before.data, "nothing is seen");
}

// --- translating

fn block(id: usize, kind: Kind, text: &str) -> Block {
    let style = Style { face: SANS, color: [0; 3], ground: [255; 3], size: 40.0, width: 1.0, score: 1.0 };
    Block {
        id,
        lines: Vec::new(),
        text: text.replace("<b>", "").replace("</b>", ""),
        marked: text.into(),
        bounds: [0; 4],
        place: [0.0; 4],
        area: None,
        style,
        align: Align::Left,
        kind,
        translate: true,
        pitch: 50.0,
        baseline: 30.0,
        ink: Vec::new(),
        room: [0; 4],
    }
}

#[test]
fn bold_words_are_told_from_their_marks() {
    let found = |text, is_bold| {
        let mut block = block(0, Kind::Text, "anything");
        block.style.face.is_bold = is_bold;
        let words = words(&block, text).into_iter().map(|(word, bold)| if bold { word.to_uppercase() } else { word });
        words.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(found("chạy <b>bài thử</b> ngay", false), "chạy BÀI THỬ ngay");
    assert_eq!(found("chạy <b>bài</b> ngay", true), "CHẠY BÀI NGAY", "the text around is bold itself");
    assert_eq!(found("a <i>b</i>\n c", false), "a <i>b</i> c");
    assert_eq!(found("<b></b>", false), "");
}

fn page_translator<'a>(translator: &'a Translator, file: &std::path::Path, forget: bool) -> PageTranslator<'a> {
    let context = Context { translator, source_lang: "en", model: "a/draft", review_model: None };
    PageTranslator::new(context, vec![("router".into(), "bộ định tuyến".into())], file.to_owned(), forget)
}

#[test]
fn a_page_is_translated_once() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("cache.json");
    let (model, prompts) = echo(&[]);
    let translator = Translator::new(Setup::new(model, None));
    let blocks = [block(0, Kind::Title, "Model routing"), block(3, Kind::Text, "The <b>router</b> is fast")];
    let blocks: Vec<&Block> = blocks.iter().collect();
    let first = page_translator(&translator, &file, false).translate(1, 3, &blocks, None).unwrap();
    assert_eq!((first.outputs[&0].as_str(), first.outputs[&3].as_str()), ("VI:Model routing", "VI:The <b>router</b> is fast"));
    assert!(!first.is_cached && first.missing.is_empty() && first.unchanged.is_empty());
    {
        let prompts = prompts.lock().unwrap();
        assert_eq!(prompts.len(), 1);
        for part in ["This is page 2 of 3 of a document made of images", "2. Title of this page: Model routing", "| router | bộ định tuyến |"] {
            assert!(prompts[0].contains(part), "{part}");
        }
    }
    let again = page_translator(&translator, &file, false).translate(1, 3, &blocks, None).unwrap();
    assert!(again.is_cached && again.outputs == first.outputs && prompts.lock().unwrap().len() == 1);
    assert!(!page_translator(&translator, &file, false).translate(1, 3, &blocks, Some("a figure")).unwrap().is_cached);
    assert!(!page_translator(&translator, &file, true).translate(1, 3, &blocks, None).unwrap().is_cached, "told to forget");
}

#[test]
fn what_the_model_leaves_out_is_asked_for_once_more() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("cache.json");
    let texts = [block(0, Kind::Text, "Encoder"), block(1, Kind::Text, "Decoder"), block(2, Kind::Text, "Softmax")];
    let blocks: Vec<&Block> = texts.iter().collect();
    let answer = |items: serde_json::Value| Ok(items.to_string());
    let script = Script::new([
        answer(json!([{"id": 0, "output": "Bộ mã hóa"}])),
        answer(json!([{"id": 1, "output": "Bộ giải mã"}, {"id": 2, "output": "softmax"}])),
        answer(json!([{"id": 0, "output": "Bộ mã hóa"}])),
        answer(json!([])),
        Err(error("hết tiền", "billing")),
    ]);
    let translator = Translator::new(Setup::new(script.model(), None));
    let all = page_translator(&translator, &file, true).translate(0, 1, &blocks, None).unwrap();
    assert!(all.missing.is_empty() && all.unchanged == [2] && all.outputs[&1] == "Bộ giải mã");
    std::fs::remove_file(&file).unwrap();
    let some = page_translator(&translator, &file, true).translate(0, 1, &blocks, None).unwrap();
    assert_eq!((some.missing, some.outputs[&1].as_str()), (vec![1, 2], "Decoder"), "better its own text than none");
    assert!(!file.exists(), "a page with gaps is asked for again by the next run");
    let error = page_translator(&translator, &file, true).translate(0, 1, &blocks, None).unwrap_err();
    assert_eq!(error.downcast::<LlmError>().unwrap().code.as_deref(), Some("billing"));
}

/// The figure or page is left as it is, and the run ends: the next one fills the gap.
#[test]
fn a_request_that_fails_at_the_provider_leaves_the_translation_unfinished() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("cache.json");
    let (done, label) = ([block(0, Kind::Text, "Encoder")], [block(0, Kind::Text, "Decoder")]);
    for hint in [None, Some("Labels of a figure")] {
        let down = Err(error("HTTP 500", "unavailable"));
        let script = Script::new([Ok(json!([{"id": 0, "output": "Bộ mã hóa"}]).to_string()), down, Ok(json!([{"id": 0, "output": "Bộ giải mã"}]).to_string())]);
        let translator = Translator::new(Setup::new(script.model(), None));
        let pages = page_translator(&translator, &file, true);
        pages.translate(0, 2, &done.each_ref(), hint).unwrap();
        assert!(translator.failure().is_none());
        let failed = pages.translate(1, 2, &label.each_ref(), hint).unwrap_err().downcast::<LlmError>().unwrap();
        assert!(!failed.stops_run() && failed.message.contains("trang 2"), "{failed}");
        let failure = translator.failure().expect("the run does not end well");
        assert_eq!(failure.code.as_deref(), Some("unavailable"), "{failure}");
        pages.translate(1, 2, &label.each_ref(), hint).unwrap();
        assert!(translator.failure().is_none(), "a later request translated it");
    }
}

/// Like a paragraph: what the provider refuses stays as it is, or keeps the translation it had, and the document can be finished.
#[test]
fn a_block_the_provider_refuses_does_not_spoil_its_page() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("cache.json");
    let texts = [block(0, Kind::Text, "Encoder"), block(1, Kind::Text, "Decoder"), block(2, Kind::Text, "Softmax")];
    let refused = || Err(error("content policy", "bad_request"));
    let memory = Memory::new(None, "en");
    memory.put(&source_key("Softmax"), "Softmax", "Hàm softmax");
    for (former, want) in [(None, vec![1, 2]), (Some(Former { memory, translated: [source_key("Softmax")].into(), paragraphs: FormerParagraphs::default(), is_rebuild: false }), vec![1])] {
        let script = Script::new([refused(), Ok(json!([{"id": 0, "output": "Bộ mã hóa"}]).to_string()), refused(), refused()]);
        let is_known = former.is_some();
        let translator = Translator::new(Setup { former, ..Setup::new(script.model(), None) });
        let page = page_translator(&translator, &file, true).translate(0, 1, &texts.each_ref(), None).unwrap();
        assert_eq!((page.outputs[&0].as_str(), page.missing), ("Bộ mã hóa", want));
        assert_eq!(page.outputs[&2], if is_known { "Hàm softmax" } else { "Softmax" });
        assert!(translator.failure().is_none(), "{:?}", translator.failure());
        assert!(!file.exists(), "the next run asks again");
    }
}

/// What cannot be kept is not paid for any further, and the user is told about the file, not about the model.
#[test]
fn a_problem_with_a_file_is_told_as_one() {
    let folder = tempfile::tempdir().unwrap();
    let label = [block(0, Kind::Text, "Decoder")];
    let no_folder = folder.path().join("a-file");
    std::fs::write(&no_folder, "").unwrap();
    let (good, bad) = (|name| folder.path().join(name), |name| no_folder.join(name));
    for (memory, cache) in [(bad("translations.json"), good("cache.json")), (good("translations.json"), bad("cache.json"))] {
        let model = Script::new([Ok(json!([{"id": 0, "output": "Bộ giải mã"}]).to_string())]).model();
        let translator = Translator::new(Setup { memory: Arc::new(Memory::new(Some(memory), "en")), ..Setup::new(model, None) });
        let error = page_translator(&translator, &cache, true).translate(0, 1, &label.each_ref(), None).unwrap_err();
        assert!(error.downcast_ref::<LlmError>().is_none() && error.chain().any(|cause| cause.is::<std::io::Error>()), "{error:#}");
    }
}

#[test]
fn the_kept_pages_of_a_book_are_joined() {
    let folder = tempfile::tempdir().unwrap();
    let (old, new) = (folder.path().join("old.json"), folder.path().join("new.json"));
    let write = |path, version: &str, entries| std::fs::write(path, json!({"version": version, "entries": entries}).to_string()).unwrap();
    let entries = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&new).unwrap()).unwrap()["entries"].clone();
    join_caches(&old, &new).unwrap();
    assert!(!new.exists(), "a book without image pages");
    write(&old, "1", json!({"a": 1, "b": 1}));
    join_caches(&old, &new).unwrap();
    assert_eq!(entries(), json!({"a": 1, "b": 1}));
    write(&new, "1", json!({"b": 2, "c": 2}));
    join_caches(&old, &new).unwrap();
    assert_eq!(entries(), json!({"a": 1, "b": 2, "c": 2}));
    write(&new, "2", json!({"d": 3}));
    join_caches(&old, &new).unwrap();
    assert_eq!(entries(), json!({"d": 3}), "another version");
}
