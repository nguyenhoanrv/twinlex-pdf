//! What is done to the translated PDF after BabelDOC: contents pages are drawn again, and headings, references and lists are repaired. A
//! failure here does not spoil the translation that is made already, and was paid for: the step is left out.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::time::Instant;

use mupdf::pdf::PdfDocument;
use serde_json::{Value, json};

use super::babeldoc::Translated;
use super::run::{Job, Prepared};
use super::stages::finishing;
use crate::contents_pages::{self, ContentsPage, redraw, translate::split_number};
use crate::drawing::page_swap::{add_links, copy_pages, links, remove_links, swap_in};
use crate::drawing::save::save_over;
use crate::drawing::{Faces, place_of};
use crate::file_errors::open_pdf;
use crate::llm::LlmError;
use crate::out_dir::{read_map, read_result};
use crate::pages::covered;
use crate::panics::without_panic;
use crate::paragraphs::{DrawnText, drawn_records};
use crate::retouch;
use crate::source_lang::system_prompt;
use crate::translator::Translator;

/// The numbers of pages, for the user.
fn listed(pages: impl IntoIterator<Item = usize>) -> String {
    pages.into_iter().map(|page| page.to_string()).collect::<Vec<_>>().join(", ")
}

impl Job<'_> {
    /// An error that ends the run, out of a step that can be left out.
    pub(super) fn ends_run(&self, error: &anyhow::Error) -> bool {
        self.blocking.cancel.is_cancelled() || error.downcast_ref::<LlmError>().is_some_and(LlmError::stops_run)
    }

    /// Draws the contents pages again. Returns their paragraphs for the map.
    pub(super) fn contents_pages(
        &mut self,
        prepared: &Prepared,
        translator: &Translator,
        translated: &Translated,
    ) -> anyhow::Result<Vec<Value>> {
        let since = Instant::now();
        if self.pictures.pages.is_empty() {
            finishing(self.progress, "Dựng lại trang mục lục", 0.1); // image pages are still to be translated otherwise
        }
        let records = match without_panic(|| self.redraw_contents(prepared, translator, &translated.pdf)) {
            Ok((pages, skipped, texts)) => {
                self.ensure_no_prose(&skipped)?;
                if !pages.is_empty() {
                    self.log(format!("== Mục lục: đã dựng lại trang {}", listed(pages.iter().copied())));
                }
                let scanned = self.pictures.scanned();
                self.run.result["toc"] = json!({"pages": pages, "skipped": skipped, "scanned": pages.iter().any(|page| scanned.contains(&(page - 1)))});
                drawn_records("toc", texts, &[])
            }
            Err(e) if self.ends_run(&e) => return Err(e),
            Err(e) => {
                self.run.result["toc"] = json!({"error": format!("{e:#}")});
                self.log(format!("   bỏ qua bước dựng lại mục lục: {e:#}"));
                Vec::new()
            }
        };
        self.time("toc_s", since);
        Ok(records)
    }

    /// What the translation has on the pages that are not in this run, and all pages that are translated, those of this run included.
    fn other_pages(&self) -> anyhow::Result<(Vec<Value>, BTreeSet<usize>)> {
        let total = self.input.text.len();
        let own = self.input.selected.clone().unwrap_or_else(|| (0..total).collect());
        let Some(part) = &self.input.part else { return Ok((Vec::new(), own)) };
        let translated = covered(read_result(&part.home).get("pages").and_then(Value::as_str), total)?;
        let Some(Value::Array(mut records)) = read_map(&part.home).and_then(|mut map| map.remove("paragraphs")) else {
            return Ok((Vec::new(), own));
        };
        records.retain(|record| record["page"].as_u64().is_some_and(|page| !own.contains(&(page as usize).wrapping_sub(1))));
        Ok((records, &translated | &own))
    }

    /// Refuses to put the prose that BabelDOC makes of a contents page in the place of one that was drawn before. `skipped` from 1.
    pub(super) fn ensure_no_prose(&self, skipped: &[usize]) -> anyhow::Result<()> {
        let Some(part) = self.input.part.as_ref().filter(|_| !skipped.is_empty()) else { return Ok(()) };
        let map = read_map(&part.home).unwrap_or_default();
        let drawn = map.get("paragraphs").and_then(Value::as_array).into_iter().flatten().filter(|record| record["kind"] == "toc");
        let drawn: BTreeSet<usize> = drawn.filter_map(|record| Some(record["page"].as_u64()? as usize)).collect();
        let lost: BTreeSet<usize> = skipped.iter().copied().filter(|page| drawn.contains(page)).collect();
        anyhow::ensure!(lost.is_empty(), "chưa dịch được tên mục của trang mục lục {}: giữ nguyên bản dịch cũ, hãy thử lại", listed(lost));
        Ok(())
    }

    /// Repairs headings, references and lists. `records` get their new places.
    pub(super) fn retouch(&mut self, translated: &Path, records: &mut [Value], edited: HashSet<String>) -> anyhow::Result<()> {
        let since = Instant::now();
        let progress = |done: usize, total: usize| {
            let (text, part) = (format!("Chỉnh tiêu đề và tài liệu tham khảo ({done}/{total} trang)"), done as f64 / total as f64);
            finishing(self.progress, &text, 0.6 + 0.4 * part);
        };
        let (others, known) = self.other_pages()?;
        let options = retouch::Options { edited: &edited, others: &others, known: &known, cancel: &self.blocking.cancel, progress: &progress };
        match without_panic(|| retouch::retouch(&self.input.pdf, translated, records, &options)) {
            Ok(Some(report)) => {
                for (pages, what) in [
                    (report.headings, "tiêu đề vẽ lại đúng cỡ"),
                    (report.lists, "mục danh sách vẽ lại đúng cỡ"),
                    (report.references, "đoạn tài liệu tham khảo giữ bản gốc"),
                    (report.skipped, "đoạn để nguyên vì sửa sẽ đè hoặc xóa chữ bên cạnh"),
                ] {
                    if !pages.is_empty() {
                        self.log(format!("== {} {what} (trang {})", pages.len(), listed(BTreeSet::from_iter(pages))));
                    }
                }
            }
            Ok(None) => self.log("   bản dịch có số trang khác PDF gốc, bỏ qua bước sửa tiêu đề và tài liệu tham khảo"),
            Err(e) if self.ends_run(&e) => return Err(e),
            Err(e) => self.log(format!("   bỏ qua bước sửa tiêu đề và tài liệu tham khảo: {e:#}")),
        }
        self.time("retouch_s", since);
        Ok(())
    }

    /// Tells the translator which titles of a contents page are texts that an earlier run read a little differently.
    fn find_former_titles(&self, source: &PdfDocument, page: &ContentsPage, translator: &Translator) -> anyhow::Result<()> {
        if translator.former_paragraphs().is_none() {
            return Ok(());
        }
        let (shown, parts) = (source.load_pdf_page(page.index as i32)?, page.parts());
        let places = parts.iter().map(|(part, _)| place_of(&shown, &page.frame.box_on_page(&page.area_of(*part))));
        let shown: Vec<[f64; 4]> = places.collect::<Result<_, _>>()?;
        let places = self.in_source(page.index, shown.clone())?.into_iter().zip(shown).map(<[_; 2]>::from);
        let read = places.zip(parts).map(|(places, (_, text))| (places, text.clone(), split_number(&text).1.to_owned()));
        translator.find_former(page.index, &read.collect::<Vec<_>>());
        Ok(())
    }

    /// Returns the pages that were drawn again, those that were left out, both from 1, and the texts on the first.
    fn redraw_contents(
        &self,
        prepared: &Prepared,
        translator: &Translator,
        translated: &Path,
    ) -> anyhow::Result<(Vec<usize>, Vec<usize>, Vec<DrawnText>)> {
        let (source, scanned) = (open_pdf(self.with_text())?, self.pictures.scanned());
        let pages = self.text_pages().unwrap_or_else(|| (0..self.input.text.len()).collect());
        let found = contents_pages::find(&source, pages, |page| scanned.contains(&page))?;
        for page in &found {
            self.find_former_titles(&source, page, translator)?;
        }
        let rules = system_prompt(self.input.lang);
        let names = contents_pages::translate::translate(&found, translator, &prepared.glossary, rules, self.settings.workers)?;
        let (mut pages, mut skipped) = (Vec::new(), Vec::new());
        for (page, names) in found.into_iter().zip(names) {
            match names {
                Some(names) => pages.push((page, names)),
                None => {
                    self.log(format!("   trang {}: không dịch được tên mục, giữ bản BabelDOC", page.index + 1));
                    skipped.push(page.index + 1);
                }
            }
        }
        if pages.is_empty() {
            return Ok((Vec::new(), skipped, Vec::new()));
        }
        let mut target = open_pdf(translated)?;
        anyhow::ensure!(target.page_count()? == source.page_count()?, "số trang khác PDF gốc");
        let (faces, mut texts) = (Faces::load()?, Vec::new());
        let mut work = copy_pages(&source, pages.iter().map(|(page, _)| page.index))?;
        for (n, (page, names)) in pages.iter_mut().enumerate() {
            let left = if scanned.contains(&page.index) {
                redraw::redraw_scan(&mut work, n as i32, page, names, &faces)?
            } else {
                redraw::redraw(&mut work, n as i32, page, names, &faces)?
            };
            for part in left {
                let what = page.text_of(part);
                self.log(format!("   trang {}: mục \"{what}\" không vừa chỗ hoặc có ký hiệu font không có, giữ nguyên văn", page.index + 1));
            }
            let origin = source.load_pdf_page(page.index as i32)?;
            swap_in(&mut target, page.index, &work, n)?;
            let mut drawn = target.load_pdf_page(page.index as i32)?;
            remove_links(&target, &mut drawn, |_| true)?;
            let lost = add_links(&mut target, &mut drawn, &links(&origin)?);
            if lost > 0 {
                self.log(format!("   trang {}: {lost} liên kết không gắn lại được", page.index + 1));
            }
            texts.extend(texts_of(page, names, |area| place_of(&origin, area))?);
        }
        save_over(target, translated)?;
        Ok((pages.iter().map(|(page, _)| page.index + 1).collect(), skipped, texts))
    }
}

/// The paragraphs of a contents page for the map. Their source is the title without its number, as the memory has it.
fn texts_of(
    page: &ContentsPage,
    names: &contents_pages::translate::Translations,
    place: impl Fn(&mupdf::Rect) -> Result<[f64; 4], mupdf::Error>,
) -> Result<Vec<DrawnText>, mupdf::Error> {
    let parts = page.parts().into_iter().filter_map(|(part, source)| Some((part, source, names.get(&part)?)));
    let text = |(part, source, translation): (_, String, &String)| {
        let (number, name) = split_number(&source);
        let in_front = if number.is_empty() { 0 } else { split_number(translation).0.len() };
        Ok(DrawnText {
            page: page.index,
            place: place(&page.frame.box_on_page(&page.area_of(part)))?,
            raw_source: name.to_owned(),
            raw_translation: translation[in_front..].trim_start().to_owned(),
            translation: translation.clone(),
            source,
        })
    };
    parts.map(text).collect()
}
