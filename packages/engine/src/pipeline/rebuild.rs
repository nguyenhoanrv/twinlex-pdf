//! Laying out a translation again, with its memory and what the user edited. Only paragraphs the memory does not know are asked of a model.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::book::{Job, Task, book_rev};
use super::is_good;
use super::run::has_outputs;
use crate::edits;
use crate::files::write_atomic;
use crate::json::indented;
use crate::llm::Usage;
use crate::memory::Memory;
use crate::out_dir::{RESULT_FILE, read_map};
use crate::pages::to_spec;
use crate::resume::Resume;
use crate::runs::{self, PASSES};
use crate::translator::COUNTERS;

impl Job<'_> {
    /// Lays out the pages whose translation is not what it should be. Returns no partial work when there are none.
    pub(super) fn rebuild(&mut self) -> anyhow::Result<Option<Arc<Resume>>> {
        let old = Value::Object(self.old.clone());
        anyhow::ensure!(
            is_good(&old) && has_outputs(&old),
            "chưa có bản dịch tốt trong {} để dựng lại: hãy dịch trước",
            self.home.display()
        );
        self.ensure_same_book("dựng lại")?;
        let Some(memory) = self.memory(&self.home) else {
            anyhow::bail!("chưa có bộ nhớ dịch (translations.json) của bản dịch này: hãy dịch lại từ đầu thay vì dựng lại")
        };
        let table = self.table()?;
        let translated = self.translated()?;
        let affected = self.affected_pages(&translated, &memory);
        if affected.is_empty() {
            self.rebuild_nothing(&memory)?;
            return Ok(None);
        }
        let (count, all) = (affected.len(), translated.len());
        let (task, message) = if affected == translated {
            (Task::RebuildAll(affected), format!("Dựng lại từ bộ nhớ dịch ({} mục)", memory.len()))
        } else {
            let message = format!("Dựng lại trang {} ({count}/{all} trang đã dịch) từ bộ nhớ dịch", to_spec(&affected));
            (Task::RebuildPages(affected), message)
        };
        self.work(&task, table, &message, |_, _| Ok(())).map(Some)
    }

    /// The table of terms the translation was made with; the user may have given one.
    fn table(&self) -> anyhow::Result<PathBuf> {
        let own = self.home.join(format!("{}.glossary.csv", self.name));
        let given = self.old("glossary").as_str().map(PathBuf::from);
        let found = [Some(own.clone()), given].into_iter().flatten().find(|table| table.is_file());
        found.ok_or_else(|| anyhow::anyhow!("thiếu bảng thuật ngữ {}: hãy dịch lại từ đầu thay vì dựng lại", own.display()))
    }

    /// The pages with something to change, each with the translated pages beside it: BabelDOC joins paragraphs across pages, so a page on
    /// its own could have other source texts, and edits would not find their paragraphs. All pages when it is not known what the PDF has.
    fn affected_pages(&self, translated: &BTreeSet<usize>, memory: &Memory) -> BTreeSet<usize> {
        let map = read_map(&self.home).filter(|map| book_rev(map) == book_rev(&self.old) && self.has_translation());
        let Some(map) = map else { return translated.clone() };
        let records = map["paragraphs"].as_array().map_or(&[][..], Vec::as_slice);
        let affected = edits::affected_pages(&self.home, records, memory);
        if affected.is_empty() {
            let changed = edits::changed_terms(&edits::load_user_glossary(&self.home), &edits::load_applied(&self.home));
            // a changed term that the map has on no page, and the memory has: nothing must be missed
            let is_missed = !changed.is_empty() && !memory.keys_matching(&changed).is_empty();
            return if is_missed { translated.clone() } else { affected };
        }
        let with_neighbours = affected.intersection(translated).flat_map(|&page| [page.saturating_sub(1), page, page + 1]);
        with_neighbours.filter(|page| translated.contains(page)).collect()
    }

    /// Nothing is laid out and no model is asked: only the edits of terms, which no page has, count as applied now.
    fn rebuild_nothing(&mut self, memory: &Memory) -> anyhow::Result<()> {
        self.run.started = true;
        self.log("== Không có thay đổi nào cần dựng lại: các trang giữ nguyên");
        edits::save_applied(&self.home, &edits::load_user_glossary(&self.home))?;
        let mut result = self.old.clone();
        for name in ["cost_note", "glossary_terms_changed", "override_rejected"] {
            result.remove(name); // of the run before
        }
        let (_, mut rejected) = edits::load_overrides(&self.home, |key| memory.source(key));
        let map = read_map(&self.home).unwrap_or_default();
        rejected.extend(edits::unplaced(&self.home, map.get("paragraphs").and_then(Value::as_array).map_or(&[], Vec::as_slice), &self.translated()?));
        if !rejected.is_empty() {
            result.insert("override_rejected".into(), rejected.into());
        }
        let usage = PASSES.iter().map(|pass| ((*pass).to_owned(), Usage::default().to_json())).collect::<Map<_, _>>();
        let stats = COUNTERS.iter().map(|name| ((*name).to_owned(), 0.into())).collect::<Map<_, _>>();
        let Value::Object(of_run) = json!({
            "rebuild": true,
            "status": "ok",
            "rebuilt_pages": "",
            "elapsed_s": self.clock.elapsed().as_secs(),
            "finished_at": runs::now(),
            "cost_usd": 0.0,
            "billing": "api",
            "proxy_stats": stats,
            "run_id": self.run.run_id,
            "run_ids": self.run_ids(),
            "usage": usage,
            "paragraph_map_llm_items": 0,
            "segments": self.segments(),
            "first_run": self.first_run(),
        }) else {
            unreachable!("it is an object")
        };
        result.extend(of_run);
        let result = Value::Object(result);
        write_atomic(&self.home.join(RESULT_FILE), &indented(&result, 2))?;
        self.run.result = result;
        Ok(())
    }
}
