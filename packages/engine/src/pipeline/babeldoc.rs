//! The pass through BabelDOC: from the source PDF to the Vietnamese one.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::ensure;
use babeldoc_engine::ir::{RenderOrder, TypesettingIrDocument, TypesettingParagraphContent};
use babeldoc_engine::stages::stages::ocr_classification::OcrMode;
use babeldoc_engine::translation::{Answer, AskError, Request};
use babeldoc_engine::{Engine, Fonts, Settings, mupdf as around};

use super::stages::Stages;
use crate::blocking::Blocking;
use crate::file_errors::open_pdf;
use crate::glossary::table::for_babeldoc;
use crate::layout::Model;
use crate::paragraphs::{Generator, SourcePage, Translation, drawn_boxes, source_pages, translations};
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
    /// The text is hidden over the picture of a scan.
    pub is_scan: bool,
    pub source_lang: &'a str,
    pub glossary: &'a Path,
    pub fonts: Fonts,
    /// The file of the layout model, and the folder that keeps what Core ML makes of it.
    pub layout_model: &'a Path,
    pub layout_cache: &'a Path,
    /// How many requests may wait for an answer at once.
    pub workers: usize,
    /// The rules that find the paragraphs.
    pub generator: Generator,
    pub translator: &'a Translator,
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

    /// `started` is called when the source is ready, just before BabelDOC reads it.
    pub fn run(self, started: impl FnOnce()) -> anyhow::Result<Translated> {
        let prepared = self.work.join("prepared.pdf");
        let boxes = around::prepare(self.source, &prepared)?;
        let has_filled_rules = self.repair(&prepared)?;
        self.blocking.check()?;
        started();

        let engine = Engine::new(
            self.fonts,
            Settings {
                lang_out: "vi".into(),
                pages: self.pages.map(|pages| pages.iter().copied().collect()),
                min_text_length: if self.source_lang == JAPANESE { MIN_JAPANESE_LENGTH } else { MIN_TEXT_LENGTH },
                custom_prompt: Some(system_prompt(self.source_lang).to_owned()),
                glossaries: vec![for_babeldoc(self.glossary)?],
                workers: self.workers,
                boxes_as_before: self.generator == Generator::PythonCore,
                // filled shapes that belong to no formula are deleted; a rule left where it was is better than a lost one
                remove_non_formula_lines: !has_filled_rules,
                // white boxes cover the picture under the translation; what was read says nothing about bold and italic
                ocr_mode: if self.is_scan { OcrMode::On } else { OcrMode::Auto },
                rich_text: !self.is_scan,
                ..Default::default()
            },
        );
        let hooks = self.stages;
        let document = engine.parse(&prepared, hooks)?;
        let (mut document, is_scan) = engine.detect_scan(document, hooks)?;
        ensure!(!is_scan, "PDF là bản quét, không có chữ để dịch");
        {
            let mut model = Model::load(self.layout_model, self.layout_cache, self.blocking)?;
            let pages = open_pdf(&prepared)?;
            engine.layout(&mut document, |page| model.page(&pages, page), hooks)?;
        }
        let document = engine.paragraphs(document, &prepared, &around::MuPdf, hooks)?;
        let document = engine.styles(document, hooks)?;
        let pages = source_pages(&document);

        let ask = |request: &Request<'_>| match self.translator.answer(request.prompt) {
            Ok(answer) => Ok(Answer::Text(without_thoughts(&answer).to_owned())),
            Err(error) => Err(match self.translator.take_file_error() {
                Some(cause) => AskError::Stop(anyhow::Error::from(cause).context("không ghi được phần đã dịch")),
                None if error.stops_run() => AskError::Stop(error.into()),
                None => AskError::Failed(error.to_string()),
            }),
        };
        let translated = engine.translate(document, &ask, hooks)?;
        if let Some(error) = self.translator.failure() {
            return Err(error.into()); // a translation with gaps is not a finished one; the next run fills them
        }
        let translations = translations(&translated.tracking);

        let mut document = engine.typeset(translated.document, hooks)?;
        if self.is_scan {
            write_one_after_another(&mut document);
        }
        let drawn = drawn_boxes(&document);
        let whole = self.work.join("whole-fonts.pdf");
        let written = engine.write(document, &prepared, &whole, hooks)?;
        self.blocking.check()?;
        hooks.saving();
        let pdf = self.work.join("translated.pdf");
        around::finish(&whole, &pdf, &boxes, &around::Finish::after(&engine, &written))?;
        hooks.saved();
        Ok(Translated { pdf, pages, translations, drawn })
    }
}

#[cfg(test)]
mod tests {
    use super::without_thoughts;

    #[test]
    fn thoughts_are_no_translation() {
        assert_eq!(without_thoughts(" <think>Hmm,\nlet me see</think>\n Bản dịch \n"), "Bản dịch");
        assert_eq!(without_thoughts("Thẻ <think> là gì</think>"), "Thẻ <think> là gì</think>");
        assert_eq!(without_thoughts("<think>không có phần đóng"), "<think>không có phần đóng");
    }
}
