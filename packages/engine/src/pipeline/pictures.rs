//! Pages that are pictures. Slides and photos are read, painted over and written again in Vietnamese. A scan of a document gets hidden text, and
//! then goes the way of a document with text. Text inside the figures of a page with text is redrawn like a slide, after BabelDOC.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use anyhow::ensure;
use mupdf::Rect;
use mupdf::pdf::{PdfDocument, PdfPage};
use serde_json::{Value, json};

use super::babeldoc::Translated;
use super::run::{Job, Prepared};
use super::stages::{TRANSLATE, TRANSLATED, finishing};
use super::{OCR, OcrMode};
use crate::cancel::Cancelled;
use crate::downloads::{OCR_MODELS, megabytes_missing};
use crate::drawing::save::save_over;
use crate::drawing::{Faces, place_of};
use crate::file_errors::{file_code_of, open_pdf};
use crate::glossary::table::read_terms_in_order;
use crate::image_page::figures::{self, Figure};
use crate::image_page::layout::Block;
use crate::image_page::read::{Engine, Reader};
use crate::image_page::render::Rendering;
use crate::image_page::slanted::{self, Texts};
use crate::image_page::translate::{CACHE_FILE, Context, PageTranslator, Translated as Answers};
use crate::json::round;
use crate::ocr::{Bounds, Line, Reading};
use crate::out_dir::{read_map, read_result};
use crate::page_text::{self, MIN_CHARS, count_chars};
use crate::pages::to_spec;
use crate::panics::without_panic;
use crate::paragraphs::{DrawnText, place_in};
use crate::picture::page::page_picture;
use crate::replace::Replacement;
use crate::scan::{self, hidden_text::HiddenText};
use crate::translator::Translator;
use crate::{image_pages, parallel};

/// What a run knows of the pages that are pictures.
#[derive(Default)]
pub(super) struct Pictures {
    /// The pages (from 0) to paint over, with the lines read on them.
    pub pages: BTreeMap<usize, Vec<Line>>,
    /// The copy of a scan that has text, and by how many degrees each page was turned to the left to be level.
    pub scan: Option<(PathBuf, BTreeMap<usize, f64>)>,
    /// What was written on pictures, for the paragraph map.
    pub texts: Vec<DrawnText>,
    /// Files that go beside the translation.
    pub files: Vec<Replacement>,
}

impl Pictures {
    /// The pages (from 0) whose text was read from the picture of a scan.
    pub(super) fn scanned(&self) -> BTreeSet<usize> {
        self.scan.iter().flat_map(|(_, angles)| angles.keys().copied()).collect()
    }
}

/// What an earlier run made of the pages without text.
#[derive(Default)]
struct Before {
    /// Those that were painted over.
    drawn: BTreeSet<usize>,
    /// Those that have hidden text in `copy`, the copy of the scan.
    read: BTreeSet<usize>,
    copy: Option<PathBuf>,
    /// Those that were left as they were. Laying the translation out again does not pay for more.
    left: BTreeSet<usize>,
}

/// An image page after its translation, ready to be drawn.
struct Redrawn {
    page: usize,
    blocks: usize,
    answers: Answers,
    rendering: Rendering,
    /// The texts with their places and the blocks that stayed as they were.
    texts: Vec<DrawnText>,
    missing: Vec<Value>,
    unchanged: Vec<Value>,
}

/// A figure whose labels were drawn in Vietnamese.
struct DrawnFigure {
    warnings: Vec<Value>,
    missing: Vec<Value>,
    texts: Vec<DrawnText>,
}

/// What `work` makes of each item. One that fails, or panics, does not take the others with it, which were paid for; only an error that
/// `ends_all` does.
pub(super) fn each_apart<T, R>(
    items: &[T],
    ends_all: impl Fn(&anyhow::Error) -> bool,
    mut work: impl FnMut(usize, &T) -> anyhow::Result<R>,
) -> anyhow::Result<Vec<anyhow::Result<R>>> {
    let one = |(n, item)| match without_panic(|| work(n, item)) {
        Err(error) if ends_all(&error) => Err(error),
        result => Ok(result),
    };
    items.iter().enumerate().map(one).collect()
}

/// The blocks that were translated, for the paragraph map.
fn drawn_texts(page: &PdfPage, index: usize, texts: &Texts, answers: &Answers) -> Result<Vec<DrawnText>, mupdf::Error> {
    let blocks = texts.blocks().filter(|block| block.translate && !answers.missing.contains(&block.id));
    let found = blocks.filter_map(|block| Some((block, answers.outputs.get(&block.id)?)));
    let text = |(block, output): (&Block, &String)| {
        Ok(DrawnText {
            page: index,
            place: place_of_block(page, block)?,
            source: block.text.clone(),
            translation: figures::with_plain_punctuation(output), // as it is drawn
            raw_source: block.marked.clone(),
            raw_translation: output.clone(),
        })
    };
    found.map(text).collect()
}

/// Tells the translator which blocks of a page (from 0) are texts that an earlier run read a little differently.
fn find_former(translator: &Translator, document: &PdfDocument, page: usize, texts: &Texts) -> Result<(), mupdf::Error> {
    if translator.former_paragraphs().is_none() {
        return Ok(());
    }
    let shown = document.load_pdf_page(page as i32)?;
    let read = |block: &Block| Ok(([place_of_block(&shown, block)?; 2], block.text.clone(), block.marked.clone()));
    let read = texts.blocks().filter(|block| block.translate).map(read).collect::<Result<Vec<_>, mupdf::Error>>()?;
    translator.find_former(page, &read);
    Ok(())
}

fn place_of_block(page: &PdfPage, block: &Block) -> Result<Bounds, mupdf::Error> {
    let [x0, y0, x1, y1] = block.place.map(|v| v as f32);
    place_of(page, &Rect::new(x0, y0, x1, y1))
}

/// The texts of some blocks, with their page from 1.
fn named(page: usize, texts: &Texts, ids: &[usize]) -> Vec<Value> {
    texts.blocks().filter(|block| ids.contains(&block.id)).map(|block| json!({"page": page + 1, "text": block.text})).collect()
}

impl Job<'_> {
    /// The pages to translate, from 0.
    fn wanted(&self) -> BTreeSet<usize> {
        self.input.selected.clone().unwrap_or_else(|| (0..self.input.text.len()).collect())
    }

    /// The pages BabelDOC translates; `None` takes them all.
    pub(super) fn text_pages(&self) -> Option<BTreeSet<usize>> {
        if self.pictures.pages.is_empty() {
            return self.input.selected.clone();
        }
        Some(self.wanted().into_iter().filter(|page| !self.pictures.pages.contains_key(page)).collect())
    }

    pub(super) fn has_text_pages(&self) -> bool {
        self.text_pages().is_none_or(|pages| !pages.is_empty())
    }

    /// Whether a page has text that was not read from a picture.
    pub(super) fn has_own_text(&self) -> bool {
        let scanned = self.pictures.scanned();
        self.text_pages().unwrap_or_else(|| self.wanted()).iter().any(|page| !scanned.contains(page))
    }

    /// Whether a page that is no picture itself has a figure that may have text in it.
    fn may_have_figures(&self, pictures: &[image_pages::ImagePage]) -> Result<bool, Cancelled> {
        let Ok(source) = open_pdf(&self.input.pdf) else { return Ok(true) };
        for page in self.wanted().into_iter().filter(|page| pictures.iter().all(|picture| picture.index != *page)) {
            self.blocking.check()?;
            if figures::find(&source, [page]).map_or(true, |found| !found.is_empty()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The PDF that has the text: the one to translate, or the copy of a scan.
    pub(super) fn with_text(&self) -> &Path {
        self.pictures.scan.as_ref().map_or(&self.input.pdf, |(copy, _)| copy)
    }

    /// Finds the pages that are pictures and reads them. Afterwards the text of every page is known.
    pub(super) fn read_pictures(&mut self, work: &Path) -> anyhow::Result<()> {
        let (ocr, mode, engine) = (self.options.ocr, self.options.image_mode, self.options.image_engine);
        let counts = count_chars(&self.input.text);
        let wanted = self.wanted();
        let mut found = Vec::new();
        if counts.iter().any(|count| *count < MIN_CHARS) {
            found = image_pages::find(&self.input.pdf, &counts)?;
            found.retain(|page| wanted.contains(&page.index));
        }
        let mut pages: Vec<usize> = found.iter().filter(|page| !page.is_turned).map(|page| page.index).collect();
        if mode == "babeldoc" || ocr == OcrMode::Force || counts.iter().all(|count| *count >= MIN_CHARS) {
            pages.clear();
            ensure!(mode != "overlay", "--image-mode overlay: PDF này không có trang chỉ có ảnh (hoặc đang dùng --ocr force)");
        }
        ensure!(
            mode != "overlay" || !pages.is_empty(),
            "--image-mode overlay: các trang được chọn đều có lớp chữ, không có trang chỉ có ảnh để vẽ lại"
        );
        if engine == Engine::Rapid
            && (!pages.is_empty() || self.options.figure_labels)
            && self.blocking.finish(megabytes_missing(&OCR_MODELS, &self.home))?.is_some()
            && (!pages.is_empty() || self.may_have_figures(&found)?)
        {
            self.get(&OCR_MODELS)?; // figures are read after the translation, but a missing model must stop the run now
        }
        // pages of the translation that is there go the way they went before: another one finds other paragraphs, whose translation is unknown
        let before = self.before(&counts)?;
        let was_read = |page: &usize| mode != "overlay" && before.read.contains(page);
        let may_read = |page: &usize| !before.left.contains(page);
        let (drawn, new): (Vec<usize>, Vec<usize>) =
            pages.into_iter().filter(|page| !was_read(page) && may_read(page)).partition(|page| mode == "overlay" || before.drawn.contains(page));
        let is_dense = if drawn.is_empty() && new.is_empty() { false } else { self.read_image_pages(&drawn, &new)? };
        let is_scan = ocr == OcrMode::Force
            || is_dense
            || wanted.iter().any(was_read)
            || (ocr == OcrMode::Auto && self.pictures.pages.is_empty() && image_pages::is_scan(&counts))
            || (ocr == OcrMode::Auto && found.iter().any(|page| may_read(&page.index) && !self.pictures.pages.contains_key(&page.index)));
        if is_scan {
            let is_picture = |page: &usize| found.iter().any(|found| found.index == *page);
            let to_read = |page: &usize| ocr == OcrMode::Force || counts[*page] == 0 || is_picture(page);
            let pages = wanted.iter().copied().filter(|page| !self.pictures.pages.contains_key(page) && may_read(page));
            let pages = pages.filter(|page| was_read(page) || to_read(page)).collect::<Vec<_>>();
            self.read_scan(work, &pages, &counts, before.copy, &before.read)?;
        }
        let scanned = self.pictures.scanned();
        let was_looked_at = |page: &usize| drawn.contains(page) || new.contains(page) || scanned.contains(page);
        self.note_unread(found.iter().map(|page| page.index).filter(|page| !was_looked_at(page)).collect(), &before.left);
        if self.pictures.pages.is_empty() { Ok(()) } else { self.add_layer(work) }
    }

    /// Reports pages that are pictures and were not read, so that text in them is still in the language of the source. A picture that was read
    /// and has no text is none of them. What an earlier run said stays true for the pages this one leaves alone.
    fn note_unread(&mut self, mut pages: BTreeSet<usize>, left: &BTreeSet<usize>) {
        if let Some(part) = &self.input.part {
            let earlier = read_result(&part.home);
            let numbers = earlier.get("unread_pages").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
            let earlier: BTreeSet<usize> = numbers.filter_map(|number| (number as usize).checked_sub(1)).collect();
            pages.retain(|page| !left.contains(page) || earlier.contains(page));
            let wanted = self.wanted();
            pages.extend(earlier.into_iter().filter(|page| !wanted.contains(page)));
        }
        if pages.is_empty() {
            return;
        }
        self.log(format!("   {} trang ảnh chưa được đọc chữ, giữ nguyên bản gốc: trang {}", pages.len(), to_spec(&pages)));
        self.run.result["unread_pages"] = pages.iter().map(|page| page + 1).collect::<Vec<_>>().into();
    }

    /// How the pages without text got into the translation that this run adds to or lays out again.
    fn before(&self, counts: &[usize]) -> anyhow::Result<Before> {
        let Some(part) = &self.input.part else { return Ok(Before::default()) };
        let has_no_text = |page: &usize| counts.get(*page).is_some_and(|count| *count < MIN_CHARS);
        let map = read_map(&part.home).unwrap_or_default();
        let records: Vec<&Value> = map.get("paragraphs").and_then(Value::as_array).into_iter().flatten().collect();
        let page_of = |record: &&Value| (record["page"].as_u64()? as usize).checked_sub(1);
        let drawn: BTreeSet<usize> = records.iter().filter(|record| record["kind"] == "image").filter_map(page_of).filter(has_no_text).collect();
        let translated: BTreeSet<usize> = records.iter().filter_map(page_of).collect();
        let copy = part.home.join(format!("{}.ocr.pdf", self.name));
        let is_rebuild = !part.is_append && !records.is_empty();
        let left: BTreeSet<usize> = (0..counts.len()).filter(|page| is_rebuild && has_no_text(page) && !translated.contains(page)).collect();
        let text = if copy.is_file() { page_text::read(&copy)? } else { Vec::new() };
        if text.len() != counts.len() {
            return Ok(Before { drawn, left, ..Before::default() });
        }
        let now = count_chars(&text);
        let read = (0..now.len()).filter(|page| now[*page] > counts[*page] && !drawn.contains(page)).collect::<BTreeSet<_>>();
        Ok(Before { left: &left - &read, read, copy: Some(copy), drawn })
    }

    /// Reads the pages to paint over: `drawn`, and `new` unless most of those are pages of a document, dense with small text and formulas.
    /// BabelDOC lays these out better; true says so.
    fn read_image_pages(&mut self, drawn: &[usize], new: &[usize]) -> anyhow::Result<bool> {
        let pages: Vec<usize> = drawn.iter().chain(new).copied().collect();
        let (since, engine) = (Instant::now(), self.options.image_engine);
        self.progress.stage(OCR, &format!("Đọc chữ trong ảnh bằng {}", engine.name()));
        self.log(format!("== {} trang chỉ có ảnh: đọc chữ bằng {}", pages.len(), engine.name()));
        let mut reader = Reader::open(engine, &self.home)?;
        let document = open_pdf(&self.input.pdf)?;
        let mut dense = 0;
        for (n, page) in pages.iter().enumerate() {
            self.blocking.check()?;
            let image = page_picture(&document, *page)?.image;
            let lines = reader.read(&image, Reading::of(self.input.lang))?;
            dense += usize::from(new.contains(page) && engine.is_document_page(&image, &lines));
            self.pictures.pages.insert(*page, lines);
            self.progress.units(OCR, n as u64 + 1, pages.len() as u64);
        }
        self.time("vision_s", since);
        let is_dense = !new.is_empty() && dense * 2 >= new.len();
        if is_dense {
            self.log(format!(
                "== {dense}/{} trang ảnh là trang tài liệu dày chữ: dùng đường OCR + BabelDOC (ép vẽ lại bằng --image-mode overlay)",
                new.len()
            ));
            self.pictures.pages.retain(|page, _| !new.contains(page));
        }
        if !self.pictures.pages.is_empty() {
            self.run.result["image_pages"] = self.pictures.pages.keys().map(|page| page + 1).collect::<Vec<_>>().into();
        }
        Ok(is_dense)
    }

    /// Gives the glossary step the text that was read, and leaves a copy of the PDF that shows what was read where.
    fn add_layer(&mut self, work: &Path) -> anyhow::Result<()> {
        for (page, lines) in &self.pictures.pages {
            self.input.text[*page] = lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n");
        }
        let has_table = self.options.glossary.is_some() || self.input.part.as_ref().is_some_and(|part| part.new_pages.is_empty());
        if has_table {
            return Ok(());
        }
        let mut document = open_pdf(&self.input.pdf)?;
        let mut text = HiddenText::load(&self.home)?;
        for (index, lines) in &self.pictures.pages {
            let picture = page_picture(&document, *index)?;
            let mut page = document.load_pdf_page(*index as i32)?;
            text.write_lines(&mut document, &mut page, &picture, lines)?;
        }
        let name = format!("{}.vision.pdf", self.name);
        let (new, place) = (work.join(&name), self.input.out_dir.join(&name));
        save_over(document, &new)?;
        self.run.result["vision_layer"] = place.to_string_lossy().into();
        self.pictures.files.push(Replacement { new: Some(new), place });
        Ok(())
    }

    /// Makes the copy of the PDF that has text on `pages`. What an earlier run read stays (`read`, pages of `copy`): another reading would
    /// differ in a few letters, and the translations and edits of those paragraphs would not be found. `counts` are the characters of each
    /// page in the user's PDF.
    fn read_scan(&mut self, work: &Path, pages: &[usize], counts: &[usize], copy: Option<PathBuf>, read: &BTreeSet<usize>) -> anyhow::Result<()> {
        self.get(&OCR_MODELS)?;
        let (since, name) = (Instant::now(), format!("{}.ocr.pdf", self.name));
        let (new, place) = (work.join(&name), self.input.out_dir.join(&name));
        self.progress.stage(OCR, "OCR PDF scan (RapidOCR)");
        self.log(format!("== PDF scan: OCR RapidOCR ({}) -> {}", crate::source_lang::name(self.input.lang), place.display()));
        let (known, pages): (Vec<usize>, Vec<usize>) = pages.iter().partition(|page| read.contains(page));
        let pages: Vec<scan::ToRead> = pages.into_iter().map(|index| scan::ToRead { index, is_scan: counts[index] < MIN_CHARS }).collect();
        let (count, readers) = (known.len() as u64, scan::Readers::for_pages(&self.home, known.len() + pages.len()));
        let progress = |done, _| self.progress.units(OCR, count + done, count + pages.len() as u64);
        let turned: Vec<usize> = known.iter().copied().filter(|page| counts[*page] < MIN_CHARS).collect();
        let mut angles = scan::angles(&self.input.pdf, &turned, &readers, self.blocking)?;
        let source = copy.filter(|_| !read.is_empty());
        let with_text = match &source {
            Some(copy) if pages.is_empty() => copy.clone(),
            _ => {
                let source = source.as_deref().unwrap_or(&self.input.pdf);
                angles.extend(scan::add_text(source, &new, &pages, Reading::of(self.input.lang), &readers, self.blocking, progress)?);
                self.pictures.files.push(Replacement { new: Some(new.clone()), place: place.clone() });
                new
            }
        };
        if !known.is_empty() {
            self.log(format!("   dùng lại chữ đã đọc ở {} trang", known.len()));
        }
        self.log(format!("   đã đọc {} trang, thêm lớp chữ trên ảnh", pages.len()));
        self.input.text = page_text::read(&with_text)?;
        self.run.result["ocr"] = place.to_string_lossy().into();
        self.pictures.scan = Some((with_text, angles));
        self.time("ocr_s", since);
        Ok(())
    }

    /// Places on page `index` (from 0) of the copy of a scan as places on that page of the user's PDF, which is not level.
    pub(super) fn in_source(&self, index: usize, places: Vec<Bounds>) -> anyhow::Result<Vec<Bounds>> {
        let Some(angle) = self.pictures.scan.as_ref().and_then(|(_, angles)| angles.get(&index)) else { return Ok(places) };
        let document = open_pdf(&self.input.pdf)?;
        let page = document.load_pdf_page(index as i32)?;
        if *angle == 0.0 && page.rotation()? == 0 {
            return Ok(places);
        }
        Ok(places.into_iter().map(|place| scan::place_before(&page, place, *angle)).collect::<Result<_, _>>()?)
    }

    /// Paragraphs found in the copy of a scan lie where the user's PDF shows them.
    pub(super) fn place_in_scan(&self, records: &mut [Value]) -> anyhow::Result<()> {
        for index in self.pictures.scanned() {
            let of_page = records.iter_mut().filter(|record| record["page"].as_u64() == Some(index as u64 + 1));
            let (of_page, places): (Vec<_>, Vec<_>) = of_page.filter_map(|record| place_in(record).map(|place| (record, place))).unzip();
            for (record, place) in of_page.into_iter().zip(self.in_source(index, places)?) {
                record["src_box"] = json!(place);
            }
        }
        Ok(())
    }

    fn page_translator<'a>(&'a self, prepared: &Prepared, translator: &'a Translator) -> anyhow::Result<PageTranslator<'a>> {
        let context = Context {
            translator,
            source_lang: self.input.lang,
            model: &self.settings.model,
            review_model: self.options.review.then_some(&self.settings.review_model),
        };
        let terms = read_terms_in_order(&prepared.glossary)?;
        // what is kept there knows nothing of the user's edits
        let forget = self.options.ignore_cache || !prepared.overrides.is_empty();
        Ok(PageTranslator::new(context, terms, self.input.out_dir.join(CACHE_FILE), forget))
    }

    /// Notes texts for the map, and for the memory: nobody asked the translator for those the cache of image pages had.
    fn note_texts(&mut self, translator: &Translator, texts: Vec<DrawnText>) {
        for text in &texts {
            translator.remember_drawn(&text.raw_source, &text.raw_translation);
        }
        self.pictures.texts.extend(texts);
    }

    /// Translates the image pages and draws them on the PDF of the translation, which has the other pages already.
    pub(super) fn redraw_image_pages(&mut self, prepared: &Prepared, translator: &Translator, translated: &Translated) -> anyhow::Result<()> {
        let pages = std::mem::take(&mut self.pictures.pages);
        let text_share = 1.0 - pages.len() as f64 / self.wanted().len().max(1) as f64;
        let has_text_pages = text_share > 0.0;
        if !has_text_pages {
            self.progress.stage(TRANSLATE, "Dịch và vẽ lại trang ảnh");
        }
        self.log(format!(
            "== Dịch {} trang ảnh rồi vẽ lại (soát: {}, model: {})",
            pages.len(),
            if self.options.review { "bật" } else { "tắt" },
            self.settings.model
        ));
        if has_text_pages {
            let count = self.wanted().len() - pages.len();
            self.log(format!("   {count} trang có chữ đã dịch bằng BabelDOC, trang ảnh vẽ lên trên bản đó"));
        }
        let total = self.input.text.len();
        let at_once = (self.settings.qps as usize).clamp(1, parallel::pages_at_once());
        let mut target = open_pdf(&translated.pdf)?;
        ensure!(target.page_count()? as usize == total, "PDF nền có {} trang, PDF gốc có {total} trang", target.page_count()?);
        let (faces, mut reports) = (Faces::with_signs(&self.home)?, (Vec::new(), Vec::new(), Vec::new()));
        let (mut render_s, done, mut all_texts) = (0.0, Mutex::new(0u64), Vec::new());
        {
            let page_translator = self.page_translator(prepared, translator)?;
            let redraw = |(index, lines): &(&usize, &Vec<Line>)| {
                self.blocking.check()?;
                let index = **index;
                let document = open_pdf(&self.input.pdf)?;
                let picture = page_picture(&document, index)?;
                let texts = slanted::texts(&picture, lines)?;
                find_former(translator, &document, index, &texts)?;
                let mut answers = page_translator.translate(index, total, &texts.blocks().collect::<Vec<_>>(), None)?;
                self.blocking.check()?;
                let since = Instant::now();
                let rendering = slanted::render(index, &picture, &texts, &answers.outputs, &Faces::with_signs(&self.home)?);
                answers.missing.extend(&rendering.refused);
                let redrawn = Redrawn {
                    page: index,
                    blocks: texts.blocks().count(),
                    texts: drawn_texts(&document.load_pdf_page(index as i32)?, index, &texts, &answers)?,
                    missing: named(index, &texts, &answers.missing),
                    unchanged: named(index, &texts, &answers.unchanged),
                    answers,
                    rendering,
                };
                let seconds = since.elapsed().as_secs_f64();
                let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
                *done += 1;
                let share = text_share + (1.0 - text_share) * *done as f64 / pages.len() as f64;
                self.progress.progress(TRANSLATE, TRANSLATED * share, Some((*done, pages.len() as u64)), "");
                anyhow::Ok((redrawn, seconds))
            };
            for group in pages.iter().collect::<Vec<_>>().chunks(at_once) {
                for (redrawn, seconds) in parallel::map(group, at_once, redraw)? {
                    let since = Instant::now();
                    let mut page = target.load_pdf_page(redrawn.page as i32)?;
                    redrawn.rendering.commit(&mut target, &mut page, &faces)?;
                    render_s += seconds + since.elapsed().as_secs_f64();
                    let drawn = (redrawn.rendering.drawn.len(), redrawn.blocks);
                    let note = if redrawn.answers.is_cached { ", lấy từ lần trước" } else { "" };
                    self.log(format!("   trang {}: vẽ lại {}/{} khối chữ{note}", redrawn.page + 1, drawn.0, drawn.1));
                    reports.0.extend(redrawn.rendering.warnings);
                    reports.1.extend(redrawn.missing);
                    reports.2.extend(redrawn.unchanged);
                    all_texts.extend(redrawn.texts);
                }
            }
        }
        save_over(target, &translated.pdf)?;
        self.pictures.pages = pages;
        self.note_texts(translator, all_texts);
        self.run.result["timing"]["render_s"] = round(render_s, 1).into();
        let (warnings, missing, unchanged) = reports;
        for warning in &warnings {
            let text = |name: &str| warning[name].as_str().unwrap_or_default().to_owned();
            self.log(format!("   cảnh báo bố cục: trang {}, {}: \"{}\"", warning["page"], text("type"), text("text")));
        }
        if !unchanged.is_empty() {
            let count = unchanged.len();
            self.log(format!("   {count} khối còn nguyên văn nguồn (tên riêng hoặc ký hiệu), xem image_unchanged trong result.json"));
        }
        self.run.result["layout_warnings"] = warnings.into();
        if !missing.is_empty() {
            self.run.result["image_untranslated"] = missing.into();
        }
        self.run.result["image_unchanged"] = unchanged.into();
        Ok(())
    }

    /// Translates the text in the figures of pages with text. A failure leaves the translation as it is.
    pub(super) fn figures(&mut self, prepared: &Prepared, translator: &Translator, translated: &Translated) -> anyhow::Result<()> {
        let since = Instant::now();
        match without_panic(|| self.redraw_figures(prepared, translator, &translated.pdf)) {
            Ok((report, texts)) => {
                self.run.result["figures"] = report;
                self.note_texts(translator, texts);
            }
            Err(e) if self.ends_run(&e) => return Err(e),
            Err(e) => {
                self.run.result["figures"] = json!({"error": format!("{e:#}")});
                self.log(format!("   bỏ qua bước chữ trong hình: {e:#}"));
            }
        }
        self.time("figures_s", since);
        Ok(())
    }

    fn redraw_figures(&self, prepared: &Prepared, translator: &Translator, translated: &Path) -> anyhow::Result<(Value, Vec<DrawnText>)> {
        let source = open_pdf(&self.input.pdf)?;
        let (mut pages, scanned) = (self.text_pages().unwrap_or_else(|| self.wanted()), self.pictures.scanned());
        for page in image_pages::find(&self.input.pdf, &count_chars(&self.input.text))? {
            pages.remove(&page.index);
        }
        pages.retain(|page| !scanned.contains(page)); // figures of a scan are parts of its pictures
        let found = figures::find(&source, pages)?;
        let mut report = json!({"found": found.len(), "drawn": [], "failed": [], "skipped_outputs": [], "warnings": [], "untranslated": []});
        if found.is_empty() {
            return Ok((json!({"found": 0, "drawn": []}), Vec::new()));
        }
        self.log(format!("== Chữ trong hình: {} hình dạng ảnh, đọc bằng OCR rồi dịch", found.len()));
        let mut target = open_pdf(translated)?;
        ensure!(target.page_count()? == source.page_count()?, "số trang khác PDF gốc");
        let tools = (translator, Faces::with_signs(&self.home)?, self.page_translator(prepared, translator)?);
        let mut reader = Reader::open(self.options.image_engine, &self.home)?;
        let results = each_apart(&found, |error| self.ends_run(error) || file_code_of(error.as_ref()).is_some(), |n, figure| {
            self.blocking.check()?;
            if self.pictures.pages.is_empty() {
                let part = 0.2 + 0.3 * n as f64 / found.len() as f64;
                finishing(self.progress, &format!("Dịch chữ trong hình ({n}/{})", found.len()), part);
            }
            self.redraw_figure(&source, &mut target, figure, &mut reader, &tools)
        })?;
        let mut add = |name: &str, more: Vec<Value>| report[name].as_array_mut().map(|all| all.extend(more));
        let (mut drawn_on, mut all_texts) = (BTreeSet::new(), Vec::new());
        for (Figure { page, area }, result) in found.iter().zip(results) {
            match result {
                Ok(None) => {}
                Ok(Some(figure)) => {
                    drawn_on.insert(*page);
                    add("warnings", figure.warnings);
                    add("untranslated", figure.missing);
                    let place = [area.x0, area.y0, area.x1, area.y1].map(|v| round(v.into(), 1));
                    add("drawn", vec![json!({"page": page + 1, "box": place})]);
                    all_texts.extend(figure.texts);
                }
                Err(e) => {
                    self.log(format!("   bỏ qua một hình ở trang {}: {e:#}", page + 1));
                    add("failed", vec![json!({"page": page + 1, "error": format!("{e:#}")})]);
                }
            }
        }
        if !drawn_on.is_empty() {
            save_over(target, translated)?;
            let count = report["drawn"].as_array().map_or(0, Vec::len);
            self.log(format!("   đã vẽ lại nhãn dịch trong {count} hình (trang {})", to_spec(&drawn_on)));
        }
        Ok((report, all_texts))
    }

    /// Draws the labels of one figure in Vietnamese on `target`. `None` when it has nothing to translate.
    fn redraw_figure(
        &self,
        source: &PdfDocument,
        target: &mut PdfDocument,
        figure: &Figure,
        reader: &mut Reader,
        (translator, faces, page_translator): &(&Translator, Faces, PageTranslator<'_>),
    ) -> anyhow::Result<Option<DrawnFigure>> {
        let (index, total) = (figure.page, self.input.text.len());
        let (picture, lines) = figures::read(source, figure, reader, Reading::of(self.input.lang))?;
        if !figures::has_labels(&lines) {
            return Ok(None);
        }
        let mut texts = slanted::texts(&picture, &lines)?;
        figures::leave_out_code(&lines, texts.blocks_mut());
        if !texts.blocks().any(|block| block.translate) {
            return Ok(None);
        }
        find_former(translator, source, index, &texts)?;
        let hint = figures::hint(index + 1, total);
        let mut answers = page_translator.translate(index, total, &texts.blocks().collect::<Vec<_>>(), Some(&hint))?;
        let rendering = slanted::render(index, &picture, &texts, &answers.outputs, faces);
        answers.missing.extend(&rendering.refused);
        let texts_for_map = drawn_texts(&source.load_pdf_page(index as i32)?, index, &texts, &answers)?;
        let mut page = target.load_pdf_page(index as i32)?;
        rendering.commit(target, &mut page, faces)?;
        Ok(Some(DrawnFigure { warnings: rendering.warnings, missing: named(index, &texts, &answers.missing), texts: texts_for_map }))
    }
}
