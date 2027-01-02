//! The pass through BabelDOC: from the source PDF to the Vietnamese one.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use babeldoc_engine::ir::{RenderOrder, TranslationIrDocument, TypesettingIrDocument, TypesettingParagraphContent};
use babeldoc_engine::stages::stages::ocr_classification::OcrMode;
use babeldoc_engine::translation::{Answer, AskError, Request};
use babeldoc_engine::{Engine, Fonts, Hooks, Settings, mupdf as around};

use super::mixed::Engines;
use super::stages::Stages;
use crate::blocking::Blocking;
use crate::file_errors::open_pdf;
use crate::former_paragraphs::FormerParagraph;
use crate::glossary::table::for_babeldoc;
use crate::layout::Model;
use crate::ocr::Bounds;
use crate::paragraphs::{Generator, SourcePage, Translation, drawn_boxes, source_pages, translations};
use crate::pdf_store;
use crate::source::{hidden_text, math_rules};
use crate::source_lang::{JAPANESE, system_prompt};
use crate::text::strip;
use crate::translator::Translator;

/// Shorter paragraphs stay as they are. Japanese headings are as short as two characters (概要).
const MIN_TEXT_LENGTH: usize = 5;
const MIN_JAPANESE_LENGTH: usize = 1;

pub struct Pass<'a> {
    pub source: &'a Path,
    /// A folder for this pass alone.
    pub work: &'a Path,
    /// The pages to translate, from 0; `None` takes them all.
    pub pages: Option<&'a BTreeSet<usize>>,
    /// The pages (from 0) whose text is hidden over the picture of a scan.
    pub scanned: &'a BTreeSet<usize>,
    pub source_lang: &'a str,
    pub glossary: &'a Path,
    /// Loads the fonts; an engine keeps them.
    pub fonts: &'a dyn Fn() -> anyhow::Result<Fonts>,
    /// The file of the layout model, and the folder that keeps what Core ML makes of it.
    pub layout_model: &'a Path,
    pub layout_cache: &'a Path,
    /// How many requests may wait for an answer at once.
    pub workers: usize,
    /// The rules that find the paragraphs.
    pub generator: Generator,
    pub translator: &'a Translator,
    /// Places on a page (from 0) of `source` as places on that page of the user's PDF.
    pub in_source: &'a dyn Fn(usize, Vec<Bounds>) -> anyhow::Result<Vec<Bounds>>,
    pub blocking: &'a Blocking,
    pub stages: &'a Stages<'a>,
    pub log: &'a (dyn Fn(String) + Sync),
}

/// What the pass made.
pub struct Translated {
    pub pdf: PathBuf,
    pub pages: Vec<SourcePage>,
    pub translations: Vec<Translation>,
    pub drawn: HashMap<String, [f64; 4]>,
}

impl Translated {
    /// The PDF as it is, to draw image pages on.
    pub fn untouched(source: &Path, work: &Path) -> std::io::Result<Self> {
        let pdf = work.join("translated.pdf");
        std::fs::copy(source, &pdf)?;
        Ok(Self { pdf, pages: Vec::new(), translations: Vec::new(), drawn: HashMap::new() })
    }
}

/// An answer without what some models say while they think.
fn without_thoughts(answer: &str) -> &str {
    let answer = strip(answer);
    answer.strip_prefix("<think>").and_then(|rest| rest.split_once("</think>")).map_or(answer, |(_, answer)| strip(answer))
}

/// Over the picture of a scan BabelDOC draws the first letter of every paragraph, then every second one, and so on. That looks right, but text
/// that is selected, searched or copied would be a jumble.
fn write_one_after_another(document: &mut TypesettingIrDocument) {
    for page in document.pages_mut() {
        let letters = page.paragraphs_mut().iter_mut().flat_map(|paragraph| paragraph.content_mut());
        let letters = letters.filter_map(|part| if let TypesettingParagraphContent::RenderedCharacter { value } = part { Some(value) } else { None });
        for (n, letter) in letters.filter(|letter| matches!(letter.render_order(), RenderOrder::OcrForeground { .. })).enumerate() {
            letter.set_render_order(RenderOrder::OcrForeground { sub: n as i64 + 1 });
        }
    }
}

fn typeset(engine: &Engine, document: TranslationIrDocument, hooks: &dyn Hooks) -> anyhow::Result<TypesettingIrDocument> {
    let mut document = engine.typeset(document, hooks)?;
    write_one_after_another(&mut document);
    Ok(document)
}

impl Pass<'_> {
    /// Changes in the copy of the source what BabelDOC would get wrong; returns whether formula rules were changed.
    fn repair(&self, copy: &Path) -> anyhow::Result<bool> {
        let buried = hidden_text::buried(copy, self.pages)?;
        if !buried.is_empty() {
            hidden_text::lift(copy, &buried)?;
            for index in hidden_text::buried(copy, Some(&buried))? {
                (self.log)(format!("   trang {}: không đưa được lớp chữ lên trên ảnh quét, bản dịch của trang có thể bị ảnh che", index + 1));
            }
        }
        let filled = math_rules::fill(copy, self.pages).unwrap_or_else(|e| {
            (self.log)(format!("   bỏ qua bước giữ vạch công thức: {e}")); // complete without it, only some rules stay behind
            0
        });
        Ok(filled > 0)
    }

    /// The paragraphs of the translation that is there which were found again, by their names in this run.
    fn former(&self, pages: &[SourcePage]) -> anyhow::Result<HashMap<String, &FormerParagraph>> {
        let (mut found, Some(former)) = (HashMap::new(), self.translator.former_paragraphs()) else { return Ok(HashMap::new()) };
        for page in pages {
            let number = page.number as usize;
            let places = (self.in_source)(number, page.paragraphs.iter().map(|paragraph| paragraph.place).collect())?;
            let read: Vec<([Bounds; 2], &str)> =
                places.into_iter().zip(&page.paragraphs).map(|(place, paragraph)| ([place, paragraph.place], &*paragraph.text)).collect();
            let same = page.paragraphs.iter().zip(former.find(number, &read));
            found.extend(same.filter_map(|(paragraph, former)| Some((paragraph.id.clone(), former?))));
        }
        Ok(found)
    }

    /// `started` is called when the source is ready, just before BabelDOC reads it.
    pub fn run(self, started: impl FnOnce()) -> anyhow::Result<Translated> {
        let prepared = self.work.join("prepared.pdf");
        pdf_store::use_own(); // BabelDOC opens documents itself
        let boxes = around::prepare(self.source, &prepared)?;
        let has_filled_rules = self.repair(&prepared)?;
        self.blocking.check()?;
        started();

        let wanted = match self.pages {
            Some(pages) => pages.clone(),
            None => (0..open_pdf(&prepared)?.page_count()? as usize).collect(),
        };
        let glossary = for_babeldoc(self.glossary)?;
        let make = |is_scan| {
            let settings = Settings {
                lang_out: "vi".into(),
                pages: self.pages.map(|pages| pages.iter().copied().collect()),
                min_text_length: if self.source_lang == JAPANESE { MIN_JAPANESE_LENGTH } else { MIN_TEXT_LENGTH },
                custom_prompt: Some(system_prompt(self.source_lang).to_owned()),
                glossaries: vec![glossary.clone()],
                workers: self.workers,
                boxes_as_before: self.generator == Generator::PythonCore,
                // filled shapes that belong to no formula are deleted; a rule left where it was is better than a lost one
                remove_non_formula_lines: !has_filled_rules,
                // boxes in the colour of the page cover the picture under the translation; what was read says nothing about bold and italic
                ocr_mode: if is_scan { OcrMode::On } else { OcrMode::Auto },
                rich_text: !is_scan,
                ..Default::default()
            };
            Ok(Engine::new((self.fonts)()?, settings))
        };
        let (engines, hooks) = (Engines::new(&wanted, self.scanned, make)?, self.stages);
        let engine = &engines.main;
        let mut document = engines.start(engine.parse(&prepared, hooks)?, hooks)?;
        {
            let mut model = Model::load(self.layout_model, self.layout_cache, self.blocking)?;
            let pages = open_pdf(&prepared)?;
            engine.layout(&mut document, |page| model.page(&pages, page), hooks)?;
        }
        let document = engines.paragraphs(document, &prepared, hooks)?;
        let document = engine.styles(document, hooks)?;
        let pages = source_pages(&document);

        let former = self.former(&pages)?;
        let ask = |request: &Request<'_>| {
            for read in &request.paragraphs {
                read.debug_id.and_then(|id| former.get(id)).inspect(|former| self.translator.take_for(read.text, former));
            }
            match self.translator.answer(request.prompt) {
            Ok(answer) => Ok(Answer::Text(without_thoughts(&answer).to_owned())),
            Err(error) => Err(match self.translator.take_file_error() {
                Some(cause) => AskError::Stop(anyhow::Error::from(cause).context("không ghi được phần đã dịch")),
                None if error.stops_run() => AskError::Stop(error.into()),
                None => AskError::Failed(error.to_string()),
            }),
            }
        };
        let translated = engines.translate(document, &ask, hooks)?;
        let translations = translations(&translated.tracking);

        let document = typeset(engine, translated.document, hooks)?;
        let drawn = drawn_boxes(&document);
        let whole = self.work.join("whole-fonts.pdf");
        let written = engine.write(document, &prepared, &whole, hooks)?;
        self.blocking.check()?;
        hooks.saving();
        let pdf = self.work.join("translated.pdf");
        around::finish(&whole, &pdf, &boxes, &around::Finish::after(engine, &written))?;
        hooks.saved();
        Ok(Translated { pdf, pages, translations, drawn })
    }
}

#[cfg(test)]
mod tests {
    use babeldoc_engine::stages::stages::layout_parser::{Coordinate, ModelBox};
    use babeldoc_engine::{NoHooks, PageBoxes};
    use mupdf::{Point, Rect, Size};
    use serde_json::{Value, json};

    use super::*;
    use crate::drawing::save::save_over;
    use crate::drawing::{Canvas, Face, Faces, Run};
    use crate::page_text;
    use crate::picture::Picture;
    use crate::picture::page::to_image;
    use crate::review::requests::source_of_single;

    /// Two paragraphs over the picture of a scan.
    #[test]
    fn the_paragraphs_of_a_scan_are_written_one_after_another() {
        let texts = ["The first paragraph has words of its own.", "Another one follows it, and is longer."];
        let folder = tempfile::tempdir().unwrap();
        let [source, target] = ["scan.pdf", "translated.pdf"].map(|name| folder.path().join(name));
        let (mut scan, size) = (pdf_store::new(), Size::new(400.0, 300.0));
        scan.new_page(size).unwrap();
        let mut page = scan.load_pdf_page(0).unwrap();
        let faces = Faces::load().unwrap();
        let mut canvas = Canvas::new(&mut scan, &mut page, &faces).unwrap();
        canvas.image(&to_image(&Picture::filled(40, 30, [250; 3])).unwrap(), &Rect::new(0.0, 0.0, size.width, size.height)).unwrap();
        for (n, text) in texts.iter().enumerate() {
            let face = Face { is_serif: false, is_bold: false };
            canvas.text(&Run::new(*text, Point::new(40.0, 60.0 + 100.0 * n as f32), 12.0, face, [0.0; 3])).unwrap();
        }
        canvas.commit().unwrap();
        save_over(scan, &source).unwrap();

        // the one font of BabelDOC's family that lies in this repository
        let font = "NotoSans-Regular.ttf";
        let table: Value = serde_json::from_str(include_str!("fonts.json")).unwrap();
        let family = json!({"normal": [font], "script": [font], "fallback": [font], "base": [font]});
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src/twinlex/data/fonts");
        let fonts = Fonts::load(&family, &table["fonts"], &fonts).unwrap();
        let settings = Settings { lang_out: "vi".into(), ocr_mode: OcrMode::On, rich_text: false, ..Default::default() };
        let (engine, hooks) = (Engine::new(fonts, settings), &NoHooks);
        let (mut document, _) = engine.detect_scan(engine.parse(&source, hooks).unwrap(), hooks).unwrap();
        let boxes = [0.0, 100.0].map(|down| ModelBox {
            xyxy: [35.0, 45.0 + down, 365.0, 70.0 + down].map(Coordinate::F32),
            conf: 0.9,
            class_name: "plain text".into(),
        });
        let boxes = |_| Ok(PageBoxes { index: None, mediabox: Some([size.width.into(), size.height.into()]), boxes: boxes.to_vec() });
        engine.layout(&mut document, boxes, hooks).unwrap();
        let document = engine.paragraphs(document, &source, &around::MuPdf, hooks).unwrap();
        let document = engine.styles(document, hooks).unwrap();
        let in_capitals = |request: &Request<'_>| Ok(Answer::Text(source_of_single(request.prompt).to_uppercase()));
        let translated = engine.translate(document, &in_capitals, hooks).unwrap();
        let document = typeset(&engine, translated.document, hooks).unwrap();
        engine.write(document, &source, &target, hooks).unwrap();

        let text = page_text::read(&target).unwrap().remove(0);
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(texts.iter().all(|paragraph| text.contains(&paragraph.to_uppercase())), "{text}");
    }

    #[test]
    fn thoughts_are_no_translation() {
        assert_eq!(without_thoughts(" <think>Hmm,\nlet me see</think>\n Bản dịch \n"), "Bản dịch");
        assert_eq!(without_thoughts("Thẻ <think> là gì</think>"), "Thẻ <think> là gì</think>");
        assert_eq!(without_thoughts("<think>không có phần đóng"), "<think>không có phần đóng");
    }
}
