//! Adding pages to a book that is translated in parts.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;

use super::book::{Job, Task, book_rev};
use super::{Retranslate, is_good};
use crate::edits;
use crate::out_dir::read_map;
use crate::pages::{self, canonical, to_spec};
use crate::resume::Resume;

const HINT: &str =
    "hãy dịch lại cả phần đã có (hộp thoại Dịch của app làm vậy với bản dịch này) để có bộ nhớ dịch và bản đồ đoạn rồi dịch thêm";

impl Job<'_> {
    /// Translates the pages the user asks for that are not translated yet, and with `retranslate` also the others.
    pub(super) fn append(&mut self, retranslate: Option<Retranslate>) -> anyhow::Result<Arc<Resume>> {
        let options = self.tools.options;
        anyhow::ensure!(options.out.is_some(), "--append cần --out: thư mục của bản dịch đã có");
        let chosen = self.chosen_pages()?;
        let done = self.translated()?;
        let new: BTreeSet<usize> = &chosen - &done;
        let again = if retranslate.is_some() { &chosen & &done } else { BTreeSet::new() };
        anyhow::ensure!(
            !new.is_empty() || !again.is_empty(),
            "các trang {} đã được dịch rồi, không có trang mới để dịch thêm",
            to_spec(&chosen)
        );
        let map_rev = read_map(&self.home).as_ref().map_or(0, book_rev);
        anyhow::ensure!(
            map_rev == book_rev(&self.old),
            "paragraphs.json (lần commit {map_rev}) và result.json (lần commit {}) không cùng một lần dịch, có thể do app bị tắt cứng lúc \
             đang ghi: hãy dựng lại bản dịch trước",
            book_rev(&self.old)
        );
        self.ensure_whole(&again)?;

        let parts = [("dịch thêm trang", &new), ("dịch lại trang", &again)];
        let parts: Vec<String> = parts.iter().filter(|(_, pages)| !pages.is_empty()).map(|(what, pages)| format!("{what} {}", to_spec(pages))).collect();
        let message = format!(
            "D{} trong cuốn sách ({} trang; đã dịch: {})",
            &parts.join(" và ")[1..],
            self.total(),
            canonical(&done, self.total()).unwrap_or_else(|| "cả cuốn".into())
        );
        let table = self.home.join(format!("{}.glossary.csv", self.name));
        let task = Task::Append { new, again, mode: retranslate };
        self.work(&task, table, &message, |job, work| match &task {
            Task::Append { again, .. } if !again.is_empty() => job.forget(again, &chosen, retranslate == Some(Retranslate::Fresh), work),
            _ => Ok(()),
        })
    }

    /// Refuses, before anything is paid for, a book with paragraphs on pages other than `again` that nothing could lay out again later.
    fn ensure_whole(&self, again: &BTreeSet<usize>) -> anyhow::Result<()> {
        let (Some(map), Some(memory)) = (read_map(&self.home), self.memory(&self.home)) else { return Ok(()) };
        let mut records = map.get("paragraphs").and_then(Value::as_array).cloned().unwrap_or_default();
        records.retain(|record| !record["page"].as_u64().is_some_and(|page| again.contains(&(page as usize).wrapping_sub(1))));
        let lost = edits::lost_keys(&self.home, &records, &memory).len();
        anyhow::ensure!(lost == 0, "{lost} đoạn đã bỏ chỗ sửa tay mà chưa có bản máy dịch: hãy dựng lại bản dịch trước rồi dịch thêm");
        Ok(())
    }

    /// Checks that pages can be added, and returns those the user asks for.
    fn chosen_pages(&self) -> anyhow::Result<BTreeSet<usize>> {
        let spec = self.tools.options.pages.as_deref().filter(|spec| !spec.trim().is_empty());
        let Some(spec) = spec else { anyhow::bail!("--append cần --pages: hãy chọn trang cần dịch thêm") };
        let home = self.home.display();
        anyhow::ensure!(
            is_good(&Value::Object(self.old.clone())),
            "chưa có bản dịch tốt trong {home} để dịch thêm: hãy dịch phần đầu trước"
        );
        anyhow::ensure!(self.translation().is_file(), "thiếu PDF bản dịch trong {home}: hãy dịch lại từ đầu");
        anyhow::ensure!(
            self.memory(&self.home).is_some() && read_map(&self.home).is_some(),
            "bản dịch trong {home} làm trước khi có bộ nhớ dịch và bản đồ đoạn nên không dịch thêm được: {HINT}"
        );
        let table = self.home.join(format!("{}.glossary.csv", self.name));
        anyhow::ensure!(table.is_file(), "thiếu bảng thuật ngữ của cuốn sách trong {home}: {HINT}");

        let pdf = self.pdf.file_name().unwrap_or_default().to_string_lossy();
        if let Some(input) = self.old("input").as_str().filter(|input| !input.is_empty()) {
            let input = Path::new(input);
            let is_same = dunce::canonicalize(input).unwrap_or_else(|_| input.to_owned()) == self.pdf;
            anyhow::ensure!(is_same, "{pdf} không phải cuốn sách của bản dịch này (bản dịch làm từ {})", input.display());
        }
        self.ensure_same_book("dịch thêm vào bản dịch cũ")?;
        let chosen = pages::parse(Some(spec), self.total()).map_err(|e| anyhow::anyhow!("--pages sai: {e}"))?.unwrap_or_default();
        anyhow::ensure!(!chosen.is_empty(), "--pages \"{spec}\" không có trang nào trong tài liệu ({} trang)", self.total());
        Ok(chosen)
    }

    /// Takes the paragraphs of the pages `again` that the model has to be asked for again out of the run's copy of the memory: all of them
    /// (`is_fresh`), or those with a term the user changed since the last rebuild, which would come back with the old one.
    ///
    /// A paragraph that is also on a page that is not in this run (a running head) keeps its translation: another one would change that page
    /// at the next rebuild. So does one the user edited: the edit counts without asking the model, and nothing but the edited text would
    /// come into the memory.
    fn forget(&self, again: &BTreeSet<usize>, chosen: &BTreeSet<usize>, is_fresh: bool, work: &Path) -> anyhow::Result<()> {
        let map = read_map(&self.home).unwrap_or_default();
        let on = |is_wanted: &dyn Fn(usize) -> bool| -> HashSet<String> {
            let records = map.get("paragraphs").and_then(Value::as_array).into_iter().flatten();
            let wanted = records.filter(|record| record["page"].as_u64().is_some_and(|page| page > 0 && is_wanted(page as usize - 1)));
            wanted.filter_map(|record| record["source_key"].as_str().map(str::to_owned)).collect()
        };
        let elsewhere = on(&|page| !chosen.contains(&page));
        let (edits, _) = edits::load_overrides(&self.home, |_| None);
        let mut keys = on(&|page| again.contains(&page));
        keys.retain(|key| !elsewhere.contains(key) && !edits.contains_key(key));
        let Some(memory) = self.memory(work).filter(|_| !keys.is_empty()) else { return Ok(()) };
        let pages = to_spec(again);
        if is_fresh {
            let dropped = memory.drop_keys(&keys);
            self.log(format!("== Dịch lại bằng câu mới: bỏ {dropped} đoạn của trang {pages} khỏi bộ nhớ dịch"));
        } else {
            let changed = edits::changed_terms(&edits::load_user_glossary(&self.home), &edits::load_applied(&self.home));
            keys = &keys & &memory.keys_matching(&changed);
            let dropped = memory.drop_keys(&keys);
            if dropped > 0 {
                self.log(format!("== Thuật ngữ đã sửa: dịch lại {dropped} đoạn của trang {pages} có thuật ngữ đó"));
            }
        }
        Ok(memory.save(false)?)
    }
}
