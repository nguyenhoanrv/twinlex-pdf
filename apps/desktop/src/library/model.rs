//! What the library says about a document, and which documents it shows in which order.

use std::cmp::Reverse;
use std::path::Path;

use chrono::DateTime;
use desktop_core::recents::{RecentEntry, RecentStatus, RecentView};
use desktop_core::settings::LibrarySort;
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

use crate::page_set::PageSet;
use crate::queue::jobs::{Jobs, Phase};
use crate::shell::library_title;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Reading,
    Translated,
    New,
    /// Something is wrong that the user has to look at.
    Issue,
}

impl Filter {
    pub const ALL: [(Filter, &'static str); 5] = [
        (Filter::All, "Tất cả"),
        (Filter::Reading, "Đang đọc"),
        (Filter::Translated, "Có bản dịch"),
        (Filter::New, "Chưa dịch"),
        (Filter::Issue, "Cần xử lý"),
    ];
}

pub const SORTS: [(LibrarySort, &str); 3] = [(LibrarySort::Read, "Mới đọc"), (LibrarySort::Added, "Mới thêm"), (LibrarySort::Name, "Tên A–Z")];

/// The first one that applies, from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    MissingPdf,
    Running,
    Waiting,
    NeedsRetranslate,
    Error,
    MissingOutputs,
    New,
    /// The pages that are translated.
    Partial(String),
    Done,
}

impl Status {
    fn of(view: &RecentView, jobs: &Jobs) -> Self {
        let entry = &view.entry;
        if !view.pdf_exists {
            return Self::MissingPdf;
        }
        let mine = || jobs.all().iter().filter(|job| job.order.pdf == entry.pdf);
        if mine().any(|job| job.phase.is_active()) {
            return Self::Running;
        }
        if mine().any(|job| job.phase == Phase::Waiting) {
            return Self::Waiting;
        }
        match entry.status {
            RecentStatus::NeedsRetranslate => Self::NeedsRetranslate,
            RecentStatus::Error => Self::Error,
            RecentStatus::New if mine().any(|job| matches!(job.phase, Phase::Failed(_))) => Self::Error,
            RecentStatus::New => Self::New,
            RecentStatus::Ok if !view.outputs_exist => Self::MissingOutputs,
            RecentStatus::Ok => partial_pages(entry).map_or(Self::Done, Self::Partial),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::MissingPdf => "Không thấy file gốc".into(),
            Self::Running => "Đang dịch".into(),
            Self::Waiting => "Đang chờ dịch".into(),
            Self::NeedsRetranslate => "Cần dịch lại".into(),
            Self::Error => "Lỗi".into(),
            Self::MissingOutputs => "Thiếu file kết quả".into(),
            Self::New => "Chưa dịch".into(),
            Self::Partial(pages) => format!("Đã dịch trang {pages}"),
            Self::Done => "Đã dịch".into(),
        }
    }

    pub fn is_issue(&self) -> bool {
        matches!(self, Self::MissingPdf | Self::NeedsRetranslate | Self::Error | Self::MissingOutputs)
    }

    /// The queue has it.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Running | Self::Waiting)
    }
}

#[derive(Clone, Debug)]
pub struct DocView {
    pub entry: RecentEntry,
    pub pdf_exists: bool,
    pub outputs_exist: bool,
    pub status: Status,
    pub title: String,
}

impl DocView {
    pub fn new(view: &RecentView, jobs: &Jobs) -> Self {
        Self {
            status: Status::of(view, jobs),
            title: library_title(&view.entry),
            entry: view.entry.clone(),
            pdf_exists: view.pdf_exists,
            outputs_exist: view.outputs_exist,
        }
    }

    pub fn matches(&self, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::Reading => is_reading(&self.entry),
            Filter::Translated => matches!(self.status, Status::Done | Status::Partial(_)),
            Filter::New => self.entry.status == RecentStatus::New,
            Filter::Issue => self.status.is_issue(),
        }
    }

    /// Every word is in a title, the name of the file or the author, whatever its accents and capitals.
    pub fn found_by(&self, query: &str, author: Option<&str>) -> bool {
        let name = file_name(&self.entry.pdf);
        let all = [self.entry.title_vi.as_deref(), self.entry.title.as_deref(), Some(name.as_str()), author];
        let all = fold(&all.into_iter().flatten().collect::<Vec<_>>().join(" "));
        fold(query).split_whitespace().all(|word| all.contains(word))
    }

    pub fn has_translation(&self) -> bool {
        self.entry.status == RecentStatus::Ok && self.outputs_exist
    }

    /// The pages that have a translation on disk.
    pub fn translated_pages(&self) -> PageSet {
        let pages = self.entry.total_pages.map_or(1, |pages| pages as usize);
        if !self.has_translation() {
            return PageSet::default();
        }
        PageSet::parse(self.entry.pages.as_deref().unwrap_or_default(), pages).unwrap_or_else(|| PageSet::whole(pages))
    }

    pub fn translation(&self) -> String {
        translation_of(&self.entry.pdf, &self.entry.out_dir)
    }
}

/// The translated PDF, where the core puts it.
pub fn translation_of(pdf: &str, out_dir: &str) -> String {
    let stem = Path::new(pdf).file_stem().unwrap_or_default().to_string_lossy();
    Path::new(out_dir).join(format!("{stem}.vi.mono.pdf")).to_string_lossy().into_owned()
}

pub fn file_name(path: &str) -> String {
    Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Without accents and capitals: "Đường" and "duong" are the same.
pub fn fold(text: &str) -> String {
    text.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).map(|c| if c == 'đ' { 'd' } else { c }).collect()
}

/// "1–12, 20–24", or `None` when every page is translated.
fn partial_pages(entry: &RecentEntry) -> Option<String> {
    let spec = entry.pages.as_deref().filter(|spec| !spec.is_empty())?;
    if let Some(pages) = entry.total_pages.map(|pages| pages as usize)
        && PageSet::parse(spec, pages).is_some_and(|set| set.len() >= pages)
    {
        return None;
    }
    Some(spec.replace('-', "–").replace(',', ", "))
}

/// Begun and not at the last page.
fn is_reading(entry: &RecentEntry) -> bool {
    entry.last_page.is_some_and(|page| entry.total_pages.is_none_or(|pages| page < pages))
}

/// A time that cannot be read is the oldest.
fn time(text: Option<&str>) -> i64 {
    text.and_then(|text| DateTime::parse_from_rfc3339(text).ok()).map_or(0, |time| time.timestamp_millis())
}

pub fn sort(docs: &mut [DocView], by: LibrarySort) {
    match by {
        LibrarySort::Read => docs.sort_by_key(|doc| Reverse(time(Some(&doc.entry.opened_at)))),
        // Older versions did not write when a document was added.
        LibrarySort::Added => docs.sort_by_key(|doc| Reverse(time(doc.entry.added_at.as_deref().or(Some(&doc.entry.opened_at))))),
        LibrarySort::Name => docs.sort_by_cached_key(|doc| (fold(&doc.title), doc.title.to_lowercase())),
    }
}

/// The document read last that is not finished.
pub fn reading_now(docs: &[DocView]) -> Option<&DocView> {
    docs.iter().filter(|doc| doc.pdf_exists && is_reading(&doc.entry)).max_by_key(|doc| time(doc.entry.last_read_at.as_deref()))
}
