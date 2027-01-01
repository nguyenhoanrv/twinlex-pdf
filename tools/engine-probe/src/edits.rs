//! Everything Twinlex does to a PDF with PyMuPDF, pikepdf and pypdfium2, done once for real. `reference/edits.py` checks the results.

use crate::pdf;
use anyhow::{Context as _, Result, ensure};
use mupdf::device::NativeDevice;
use mupdf::pdf::document::{InsertPdfOptions, InsertPosition, PageSelection};
use mupdf::pdf::page::{InsertImageOptions, PageImageSource};
use mupdf::pdf::{PdfDocument, PdfObject, PdfPage, PdfRedactImageMethod, PdfRedactLineArtMethod, PdfRedactOptions, PdfWriteOptions};
use mupdf::text_page::{TextBlockType, TextChar, TextLine};
use mupdf::{Buffer, ColorParams, Colorspace, Device, Font, Image, Matrix, Point, Quad, Rect, Text, TextPageFlags, WriteMode};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::Write as _;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

fn open(path: &Path) -> Result<PdfDocument> {
    Ok(PdfDocument::open(path.to_str().context("the path is not UTF-8")?)?)
}

fn edges(r: Rect) -> [f32; 4] {
    [r.x0, r.y0, r.x1, r.y1]
}

/// Collects what `get_texttrace` and `get_image_info` tell.
#[derive(Default)]
struct Trace {
    texts: Vec<Value>,
    images: Vec<Value>,
}

impl Trace {
    fn text(&mut self, kind: u8, text: &Text, ctm: Matrix, color: &[f32], alpha: f32) {
        for span in text.spans() {
            let m = joined(&span.trm(), &ctm);
            let places = span.items().filter(|i| i.ucs() >= 0 || i.gid() >= 0).map(|i| {
                let at = moved(&ctm, i.x(), i.y());
                json!([i.ucs(), i.gid(), at.x, at.y])
            });
            self.texts.push(json!({
                "type": kind, "font": span.font().name(), "size": m.a.hypot(m.b), "dir": [m.a, m.b], "color": color,
                "opacity": alpha, "chars": places.collect::<Vec<_>>(),
            }));
        }
    }
    fn image(&mut self, image: &Image, ctm: Matrix) {
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| moved(&ctm, x, y));
        let low = |f: fn(&Point) -> f32| corners.iter().map(f).fold(f32::INFINITY, f32::min);
        let high = |f: fn(&Point) -> f32| corners.iter().map(f).fold(f32::NEG_INFINITY, f32::max);
        self.images.push(json!({"width": image.width(), "height": image.height(), "bbox": [low(|p| p.x), low(|p| p.y), high(|p| p.x), high(|p| p.y)]}));
    }
}

struct Tracer(Rc<RefCell<Trace>>);

impl NativeDevice for Tracer {
    fn fill_text(&mut self, text: &Text, ctm: Matrix, _: &Colorspace, color: &[f32], alpha: f32, _: ColorParams) {
        self.0.borrow_mut().text(0, text, ctm, color, alpha);
    }
    fn ignore_text(&mut self, text: &Text, ctm: Matrix) {
        self.0.borrow_mut().text(3, text, ctm, &[], 1.0);
    }
    fn fill_image(&mut self, image: &Image, ctm: Matrix, _: f32, _: ColorParams) {
        self.0.borrow_mut().image(image, ctm);
    }
}

fn moved(m: &Matrix, x: f32, y: f32) -> Point {
    Point::new(x * m.a + y * m.c + m.e, x * m.b + y * m.d + m.f)
}

/// `a` first, then `b`.
fn joined(a: &Matrix, b: &Matrix) -> Matrix {
    Matrix::new(
        a.a * b.a + a.b * b.c,
        a.a * b.b + a.b * b.d,
        a.c * b.a + a.d * b.c,
        a.c * b.b + a.d * b.d,
        a.e * b.a + a.f * b.c + b.e,
        a.e * b.b + a.f * b.d + b.f,
    )
}

fn inverted(m: &Matrix) -> Matrix {
    let d = 1.0 / (m.a * m.d - m.b * m.c);
    let (a, b, c, e) = (m.d * d, -m.b * d, -m.c * d, m.a * d);
    Matrix::new(a, b, c, e, -a * m.e - c * m.f, -b * m.e - e * m.f)
}

fn union(a: Option<[f32; 4]>, b: [f32; 4]) -> [f32; 4] {
    a.map_or(b, |a| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// The box PyMuPDF gives a character (`JM_char_quad`). MuPDF's own is as high as ascender and descender say; where these are less than
/// the font size together, PyMuPDF stretches them to it. Every height Twinlex compares rests on that.
fn character_box(line: &TextLine<'_>, c: &TextChar<'_>) -> [f32; 4] {
    let (quad, size, at) = (c.quad(), c.size(), c.origin());
    let around = |q: [Point; 4]| q.iter().fold(None, |all, p| Some(union(all, [p.x, p.y, p.x, p.y]))).expect("four corners");
    let own = around([quad.ul.clone(), quad.ur.clone(), quad.ll.clone(), quad.lr.clone()]);
    let Some(font) = c.font().filter(|_| line.wmode() == WriteMode::Horizontal) else { return own };
    let (mut up, mut down) = (font.ascender(), font.descender());
    if up - down + f32::EPSILON >= 1.0 {
        return own;
    }
    if up < 1e-3 {
        (up, down) = (0.9, -0.1); // a font without shapes, as OCR programs use
    }
    let whole = up - down;
    (up, down) = (up * size / whole, down * size / whole);
    let (dx, dy) = (quad.lr.x - quad.ll.x, quad.lr.y - quad.ll.y);
    let length = dx.hypot(dy);
    let (cos, sin) = if length > 0.0 { (dx / length, dy / length) } else { (1.0, 0.0) };
    let (turn, mut back) = (Matrix::new(cos, -sin, sin, cos, 0.0, 0.0), Matrix::new(cos, sin, -sin, cos, 0.0, 0.0));
    if cos == -1.0 {
        back.d = 1.0;
    }
    let level = |p: &Point| moved(&turn, p.x - at.x, p.y - at.y);
    let (top, left, mut right) = (level(&quad.ul).y, level(&quad.ll).x.max(0.0), level(&quad.lr).x);
    if right - left < f32::EPSILON {
        let glyph = c.char().and_then(|c| font.encode_character(c as i32).ok()).unwrap_or(0);
        right = left + font.advance_glyph(glyph).unwrap_or(0.0) * size;
    }
    let flipped = cos == 1.0 && top > 0.0;
    let (top, bottom) = if flipped { (up, down) } else { (-up, -down) };
    around([(left, top), (right, top), (left, bottom), (right, bottom)].map(|(x, y)| {
        let p = moved(&back, x, y);
        Point::new(p.x + at.x, p.y + at.y)
    }))
}

pub fn read(source: &Path, out: &Path) -> Result<()> {
    let doc = open(source)?;
    let flags = TextPageFlags::PRESERVE_LIGATURES | TextPageFlags::PRESERVE_WHITESPACE | TextPageFlags::USE_CID_FOR_UNKNOWN_UNICODE;
    let began = Instant::now();
    let mut pages = Vec::new();
    for number in 0..doc.page_count()? {
        let page = doc.load_pdf_page(number)?;
        let text = page.to_text_page(flags)?;
        let (mut words, mut characters, mut blocks) = (Vec::new(), Vec::new(), Vec::new());
        for block in text.blocks().filter(|block| block.r#type() == TextBlockType::Text) {
            let mut whole: Option<[f32; 4]> = None;
            for line in block.lines() {
                let mut word = (String::new(), None);
                let mut finish = |word: &mut (String, Option<[f32; 4]>)| {
                    let (letters, place) = std::mem::take(word);
                    if let Some(place) = place.filter(|_| !letters.is_empty()) {
                        words.push(json!([letters, place]));
                    }
                };
                for c in line.chars() {
                    let (at, font, place) = (c.origin(), c.font(), character_box(&line, &c));
                    characters.push(json!([c.char(), at.x, at.y, c.size(), font.as_ref().map(Font::name), c.argb() & 0xff_ffff]));
                    whole = Some(union(whole, place));
                    match c.char() {
                        Some(c) if c > ' ' && c != '\u{a0}' && !('\u{202a}'..='\u{202e}').contains(&c) => {
                            word.0.push(c);
                            word.1 = Some(union(word.1, place));
                        }
                        _ => finish(&mut word),
                    }
                }
                finish(&mut word);
            }
            blocks.extend(whole);
        }
        let trace = Rc::new(RefCell::new(Trace::default()));
        let device = Device::from_native(Tracer(trace.clone()))?;
        page.run_contents(&device, &Matrix::IDENTITY)?;
        drop(device);
        let trace = trace.take();
        let drawings: Vec<_> = page
            .drawings()?
            .iter()
            .map(|d| json!({"rect": edges(d.rect), "items": d.items.len(), "color": d.color, "fill": d.fill, "width": d.width}))
            .collect();
        let images: Vec<_> = page.images()?.iter().map(|i| json!([i.xref, i.width, i.height])).collect();
        let links: Vec<_> = page.links_from_annotations_lossy()?.iter().map(|l| json!([edges(l.bounds), format!("{:?}", l.action)])).collect();
        pages.push(json!({
            "text": text.to_text()?, "words": words, "chars": characters, "blocks": blocks, "trace": trace.texts, "placed": trace.images,
            "drawings": drawings, "images": images, "links": links, "rotation": page.rotation()?, "ctm": matrix(&page.ctm()?),
        }));
    }
    println!("read {} pages in {:.0} ms", pages.len(), began.elapsed().as_secs_f64() * 1e3);
    std::fs::write(out, serde_json::to_vec(&json!({"pages": pages}))?)?;
    Ok(())
}

fn matrix(m: &Matrix) -> [f32; 6] {
    [m.a, m.b, m.c, m.d, m.e, m.f]
}

fn four(value: &Value) -> Result<Rect> {
    let v: [f32; 4] = serde_json::from_value(value.clone())?;
    Ok(Rect::new(v[0], v[1], v[2], v[3]))
}

/// `add_redact_annot` + `apply_redactions(images=NONE, graphics=...)`.
fn erase(page: &mut PdfPage, area: Rect, line_art: PdfRedactLineArtMethod) -> Result<()> {
    page.add_redact_annotation(area)?;
    page.apply_redactions_with_options(PdfRedactOptions {
        image_method: PdfRedactImageMethod::None,
        line_art,
        ..PdfRedactOptions::mupdf_default()
    })?;
    Ok(())
}

struct Style<'a> {
    name: &'a str,
    size: f32,
    color: [f32; 3],
    /// Applied around the start of the text, in the axes of the PDF: a rotation or a slant
    morph: Matrix,
    /// 0 fills, 3 draws nothing (the text layer of a scan)
    mode: u8,
}

/// `insert_font` + `insert_text(morph=...)`. The crate's own `Shape::insert_text` writes the same characters (with `simple: false`) but
/// turns them only by quarter circles, so the turned and slanted text needs this.
fn write_text(doc: &mut PdfDocument, page: &mut PdfPage, object: &PdfObject, font: &Font, at: Point, text: &str, style: &Style<'_>) -> Result<()> {
    let mut resources = page.resources()?;
    let mut fonts = match resources.get_dict("Font")? {
        Some(fonts) => fonts,
        None => {
            resources.dict_put("Font", doc.new_dict()?)?;
            resources.get_dict("Font")?.context("no fonts")?
        }
    };
    fonts.dict_put(style.name, doc.new_indirect(object.as_indirect()?, 0)?)?;
    let start = {
        let to_pdf = inverted(&page.ctm()?);
        moved(&to_pdf, at.x, at.y)
    };
    let mut glyphs = String::new();
    for c in text.chars() {
        let glyph = font.encode_character(c as i32)?;
        ensure!(glyph != 0, "the font has no {c:?}");
        glyphs += &format!("{glyph:04x}");
    }
    let ([r, g, b], m) = (style.color, &style.morph);
    let content = format!(
        "\nq BT {r} {g} {b} rg /{} {} Tf {} Tr {} {} {} {} {} {} Tm <{glyphs}> Tj ET Q\n",
        style.name, style.size, style.mode, m.a, m.b, m.c, m.d, start.x, start.y
    );
    page.insert_contents(doc, content.as_bytes(), true)?;
    Ok(())
}

fn length(font: &Font, text: &str, size: f32) -> Result<f32> {
    let mut sum = 0.0;
    for c in text.chars() {
        sum += font.advance_glyph(font.encode_character(c as i32)?)?;
    }
    Ok(sum * size)
}

/// `show_pdf_page(rect, source, page)` for a page without rotation: the page becomes a form that the other page draws.
fn show_page(doc: &mut PdfDocument, page: &mut PdfPage, source: &PdfDocument, number: i32, clip: Option<Rect>) -> Result<()> {
    let from = source.load_pdf_page(number)?;
    let object = from.object();
    let mut content = Vec::new();
    if let Some(contents) = object.get_dict("Contents")? {
        if contents.is_array()? {
            for index in 0..contents.len()? as i32 {
                content.extend(contents.get_array(index)?.context("contents")?.read_stream()?);
                content.push(b'\n');
            }
        } else {
            content = contents.read_stream()?;
        }
    }
    let mut buffer = Buffer::with_capacity(content.len());
    buffer.write_all(&content)?;
    let mut header = doc.new_object_from_str("<</Type/XObject/Subtype/Form>>")?;
    let media = object.get_dict_inheritable("MediaBox")?.context("MediaBox")?;
    header.dict_put("BBox", doc.graft_object(&media)?)?;
    if let Some(resources) = object.get_dict_inheritable("Resources")? {
        header.dict_put("Resources", doc.graft_object(&resources)?)?;
    }
    let form = doc.add_stream(&buffer, Some(&header), false)?;
    let mut resources = page.resources()?;
    if resources.get_dict("XObject")?.is_none() {
        resources.dict_put("XObject", doc.new_dict()?)?;
    }
    resources.get_dict("XObject")?.context("XObject")?.dict_put("Shown", doc.new_indirect(form.as_indirect()?, 0)?)?;
    page.wrap_contents(doc)?;
    let window = match clip {
        Some(area) => {
            let to_pdf = inverted(&page.ctm()?);
            let (a, b) = (moved(&to_pdf, area.x0, area.y0), moved(&to_pdf, area.x1, area.y1));
            format!("{} {} {} {} re W n ", a.x.min(b.x), a.y.min(b.y), (b.x - a.x).abs(), (b.y - a.y).abs())
        }
        None => String::new(),
    };
    // scaled to fit and centred
    let (own, other) = (page.media_box()?, from.media_box()?);
    let ((w, h), (ow, oh)) = ((own.x1 - own.x0, own.y1 - own.y0), (other.x1 - other.x0, other.y1 - other.y0));
    let scale = (w / ow).min(h / oh);
    let (x, y) = (own.x0 + (w - ow * scale) / 2.0 - other.x0 * scale, own.y0 + (h - oh * scale) / 2.0 - other.y0 * scale);
    page.insert_contents(doc, format!("q {window}{scale} 0 0 {scale} {x} {y} cm /Shown Do Q\n").as_bytes(), true)?;
    Ok(())
}

fn save(doc: &PdfDocument, out: &Path, garbage: i32) -> Result<()> {
    let mut options = PdfWriteOptions::default();
    options.set_garbage_level(garbage).set_compress(true).set_compress_fonts(true);
    Ok(doc.save_with_options(out.to_str().context("path")?, options)?)
}

pub fn edit(plan: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let plan: Value = serde_json::from_slice(&std::fs::read(plan)?)?;
    let path = |name: &str| -> Result<&Path> { Ok(Path::new(plan[name].as_str().with_context(|| name.to_owned())?)) };
    let (source, donor) = (path("source")?, path("donor")?);
    let text = plan["text"].as_str().context("text")?;
    let at = |name: &str| -> Result<Point> {
        let v: [f32; 2] = serde_json::from_value(plan[name].clone())?;
        Ok(Point::new(v[0], v[1]))
    };
    let mut notes = serde_json::Map::new();
    let mut step = |name: &str, work: &mut dyn FnMut(&Path) -> Result<Value>| {
        let began = Instant::now();
        let answer = match work(&out.join(format!("{name}.pdf"))) {
            Ok(note) => json!({"ok": true, "note": note, "ms": began.elapsed().as_secs_f64() * 1e3}),
            Err(error) => json!({"ok": false, "error": format!("{error:#}")}),
        };
        println!("{name}: {answer}");
        notes.insert(name.into(), answer);
    };

    step("redact_text", &mut |to| {
        let doc = open(source)?;
        erase(&mut doc.load_pdf_page(0)?, four(&plan["paragraph"])?, PdfRedactLineArtMethod::None)?;
        save(&doc, to, 1)?;
        Ok(Value::Null)
    });
    step("redact_lines", &mut |to| {
        let doc = open(donor)?;
        let number = plan["lines_page"].as_i64().context("lines_page")? as i32;
        erase(&mut doc.load_pdf_page(number)?, four(&plan["lines"])?, PdfRedactLineArtMethod::RemoveIfCovered)?;
        save(&doc, to, 1)?;
        Ok(Value::Null)
    });

    let bytes = std::fs::read(path("font")?)?;
    step("crate_insert_text", &mut |to| {
        let mut doc = open(source)?;
        let mut page = doc.load_pdf_page(0)?;
        let options = mupdf::shape::TextOptions { fontsize: 14.0, fontname: "Body".into(), fontfile: Some(&bytes), simple: false, ..Default::default() };
        let mut shape = mupdf::shape::Shape::new(&mut page)?;
        shape.insert_text(at("point")?, text, &options)?;
        shape.commit(&mut doc, true)?;
        save(&doc, to, 1)?;
        Ok(Value::Null)
    });
    let font = Font::from_bytes("Body", &bytes)?;
    let plain = Matrix::IDENTITY;
    let (turn, slant) = (25f32.to_radians(), 0.2);
    let styles = [
        ("insert_text", Style { name: "Body", size: 14.0, color: [0.8, 0.1, 0.1], morph: plain.clone(), mode: 0 }),
        ("insert_text_turned", Style { name: "Body", size: 14.0, color: [0.0, 0.2, 0.6], morph: Matrix::new(turn.cos(), turn.sin(), -turn.sin(), turn.cos(), 0.0, 0.0), mode: 0 }),
        ("insert_text_slanted", Style { name: "Body", size: 14.0, color: [0.0, 0.2, 0.6], morph: Matrix::new(1.0, 0.0, slant, 1.0, 0.0, 0.0), mode: 0 }),
        ("insert_text_invisible", Style { name: "Layer", size: 14.0, color: [0.0; 3], morph: plain, mode: 3 }),
    ];
    for (name, style) in &styles {
        step(name, &mut |to| {
            let mut doc = open(source)?;
            let object = doc.add_font(&font)?;
            let mut page = doc.load_pdf_page(0)?;
            write_text(&mut doc, &mut page, &object, &font, at("point")?, text, style)?;
            let full = to.with_extension("full.pdf");
            save(&doc, &full, 1)?;
            pdf::subset_fonts(&full, to, 3, true)?;
            Ok(json!({"length": length(&font, text, 14.0)?, "full_bytes": full.metadata()?.len(), "subset_bytes": to.metadata()?.len(),
                "has_glyph": [font.encode_character('ạ' as i32)? != 0, font.encode_character('中' as i32)? != 0]}))
        });
    }
    step("insert_image", &mut |to| {
        let mut doc = open(source)?;
        let mut page = doc.load_pdf_page(0)?;
        let picture = std::fs::read(path("picture")?)?;
        // the crate wants the place in the axes of the PDF, PyMuPDF in those of the page
        let (area, to_pdf) = (four(&plan["picture_place"])?, inverted(&page.ctm()?));
        let (a, b) = (moved(&to_pdf, area.x0, area.y0), moved(&to_pdf, area.x1, area.y1));
        let place = Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
        page.insert_image(&mut doc, place, PageImageSource::Bytes { data: &picture, format_hint: Some("png") }, InsertImageOptions::default())?;
        save(&doc, to, 1)?;
        Ok(Value::Null)
    });
    step("circle", &mut |to| {
        let mut doc = open(source)?;
        let mut page = doc.load_pdf_page(0)?;
        let mut shape = mupdf::shape::Shape::new(&mut page)?;
        shape.draw_circle(at("point")?, 3.0)?;
        shape.finish(&mupdf::shape::FinishOptions { color: None, fill: Some(mupdf::shape::PdfColor::Rgb([0.0; 3])), ..Default::default() })?;
        shape.commit(&mut doc, true)?;
        save(&doc, to, 1)?;
        Ok(Value::Null)
    });
    step("swap_page", &mut |to| {
        // page_swap.py: a page keeps its object, everything else comes from a page of another document
        let mut doc = open(source)?;
        let other = open(donor)?;
        let first = doc.load_pdf_page(0)?;
        let links = first.links_from_annotations_lossy()?;
        doc.insert_pdf(&other, InsertPdfOptions { source_pages: PageSelection::Pages(vec![0]), target: InsertPosition::Append, ..Default::default() })?;
        let last = doc.page_count()? - 1;
        let fresh = doc.find_page(last)?;
        let mut old = doc.find_page(0)?;
        for key in ["Contents", "Resources", "MediaBox", "CropBox", "Rotate"] {
            match fresh.get_dict_inheritable(key)? {
                Some(value) => old.dict_put(key, value)?,
                None => old.dict_delete(key)?,
            }
        }
        old.dict_delete("Annots")?;
        doc.delete_page(last)?;
        let mut page = doc.load_pdf_page(0)?;
        page.add_links(&mut doc, &links)?;
        save(&doc, to, 3)?;
        Ok(json!({"links": links.len(), "pages": doc.page_count()?}))
    });
    step("show_page", &mut |to| {
        let mut doc = open(source)?;
        let other = open(donor)?;
        let mut page = doc.load_pdf_page(0)?;
        show_page(&mut doc, &mut page, &other, 0, Some(four(&plan["window"])?))?;
        save(&doc, to, 3)?;
        Ok(Value::Null)
    });
    step("highlight", &mut |to| {
        let doc = open(source)?;
        let mut page = doc.load_pdf_page(0)?;
        let quads: Vec<Quad> = plan["quads"].as_array().context("quads")?.iter().map(|r| four(r).map(Quad::from)).collect::<Result<_>>()?;
        let mut note = page.add_highlight_annotation(quads)?;
        note.set_contents("Ghi chú thử: requirement là yêu cầu")?;
        note.set_author("Twinlex")?;
        note.update()?;
        let mut object = note.object();
        object.dict_put("Subj", doc.new_string("Ghi chú")?)?;
        save(&doc, to, 3)?;
        Ok(Value::Null)
    });
    step("metadata", &mut |to| {
        let mut doc = open(source)?;
        if doc.trailer()?.get_dict("Info")?.is_none() {
            let empty = doc.new_dict()?;
            let info = doc.add_object(&empty)?;
            // adding an object gives the document a new trailer: one asked for earlier would be written to in vain
            doc.trailer()?.dict_put("Info", info)?;
        }
        let mut info = doc.trailer()?.get_dict("Info")?.context("Info")?;
        info.dict_put("Producer", doc.new_string("Twinlex_dịch bằng AI")?)?;
        save(&doc, to, 3)?;
        Ok(Value::Null)
    });
    step("object_streams", &mut |to| {
        // splice.py saves with object streams: many small objects share one compressed stream
        use std::ffi::CString;
        let (from, file) = (CString::new(donor.to_str().context("path")?)?, CString::new(to.to_str().context("path")?)?);
        pdf::shim_save(&from, &file, 4, false, true)?;
        let plain = to.with_extension("plain.pdf");
        pdf::subset_fonts(donor, &plain, 4, false)?;
        Ok(json!({"bytes": to.metadata()?.len(), "without": plain.metadata()?.len()}))
    });
    step("rewrite_content", &mut |to| {
        // math_rules.py and turned_text.py: take the operators of a page, drop some, write them back
        let mut doc = lopdf::Document::load(donor)?;
        let pages = doc.get_pages();
        let mut dropped = 0;
        let mut total = 0;
        for id in pages.values() {
            let mut content = lopdf::content::Content::decode(&doc.get_page_content(*id))?;
            total += content.operations.len();
            content.operations.retain(|operation| operation.operator != "S");
            dropped += total;
            let bytes = content.encode()?;
            doc.change_page_content(*id, bytes)?;
        }
        doc.save(to)?;
        let _ = dropped;
        Ok(json!({"operators": total}))
    });
    step("locked", &mut |_| {
        // file_errors.py: a password, and a file that is not a PDF
        let locked = open(path("locked")?)?;
        let asks = locked.needs_password()?;
        let broken = open(path("broken")?).err().map(|e| e.to_string());
        Ok(json!({"needs_password": asks, "broken": broken}))
    });
    step("extract_image", &mut |to| {
        let doc = open(path("scan")?)?;
        let images = doc.load_pdf_page(0)?.images()?;
        let first = images.first().context("no image")?;
        let found = doc.extract_image(first.xref)?;
        std::fs::write(to.with_extension("image"), &found.encoded)?;
        Ok(json!({"xref": found.xref, "width": found.width, "height": found.height, "filter": found.filter, "bytes": found.encoded.len()}))
    });
    step("clip", &mut |to| {
        // get_pixmap(clip, dpi=200): a figure cut out of the page
        let doc = open(source)?;
        let page = doc.load_pdf_page(0)?;
        let area = four(&plan["paragraph"])?;
        let scale = 200.0 / 72.0;
        let list = page.to_display_list(true)?;
        let (x0, y0, x1, y1) = ((area.x0 * scale).floor() as i32, (area.y0 * scale).floor() as i32, (area.x1 * scale).ceil() as i32, (area.y1 * scale).ceil() as i32);
        let mut picture = mupdf::Pixmap::new(&Colorspace::device_rgb(), x0, y0, x1 - x0, y1 - y0, false)?;
        picture.clear_with(255)?;
        let device = Device::from_pixmap(&picture)?;
        list.run(&device, &Matrix::new_scale(scale, scale), Rect::new(x0 as f32, y0 as f32, x1 as f32, y1 as f32))?;
        drop(device);
        let (w, h, stride) = (picture.width() as usize, picture.height() as usize, picture.stride() as usize);
        let rgb: Vec<u8> = picture.samples().chunks(stride).take(h).flat_map(|row| &row[..w * 3]).copied().collect();
        std::fs::write(to.with_extension("rgb"), rgb)?;
        Ok(json!([w, h]))
    });
    std::fs::write(out.join("notes.json"), serde_json::to_vec_pretty(&notes)?)?;
    Ok(())
}
