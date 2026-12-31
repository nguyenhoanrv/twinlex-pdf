//! The table of contents: the one of the PDF, or one made from the headings; and the chapters with their pages.

use crate::page_set::PageSet;
use super::paragraph_map::ParagraphMap;

/// An entry that points further down than this share of the page starts in the middle of it.
pub const MID_PAGE: f32 = 0.15;

pub const FRONT_MATTER: &str = "Phần đầu sách";
const UNTITLED: &str = "(không có tiêu đề)";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub title: String,
    /// `None` when it points nowhere in the document.
    pub page: Option<usize>,
    /// Its page also holds the end of the entry before it.
    pub mid_page: bool,
    /// The heading it was made from.
    pub paragraph: Option<String>,
    pub children: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub entries: Vec<Entry>,
    /// Made by the app: the PDF has none.
    pub generated: bool,
}

/// An entry as the sidebar lists it: how deep it is, and the entry.
pub fn flatten(entries: &[Entry]) -> Vec<(usize, &Entry)> {
    fn walk<'a>(entries: &'a [Entry], depth: usize, out: &mut Vec<(usize, &'a Entry)>) {
        for entry in entries {
            out.push((depth, entry));
            walk(&entry.children, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(entries, 0, &mut out);
    out
}

/// Of `flatten`: the last entry that starts at or before `page`.
pub fn active(entries: &[(usize, &Entry)], page: usize) -> Option<usize> {
    entries.iter().rposition(|(_, entry)| entry.page.is_some_and(|p| p <= page))
}

pub fn clean_title(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn entry(title: &str, page: Option<usize>, mid_page: bool, children: Vec<Entry>) -> Entry {
    let title = clean_title(title);
    Entry { title: if title.is_empty() { UNTITLED.into() } else { title }, page, mid_page, paragraph: None, children }
}

/// Level of a heading by its number: "3" is 1, "3.1" is 2. A letter needs a number after it, so "A Simple Model" is no section A.
fn section_depth(heading: &str) -> Option<usize> {
    let (number, title) = heading.trim().split_once(char::is_whitespace)?;
    if title.trim().is_empty() {
        return None;
    }
    let mut parts = number.strip_suffix('.').unwrap_or(number).split('.');
    let first = parts.next()?;
    let digits = |s: &str| (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let rest: Vec<_> = parts.collect();
    let letter = first.len() == 1 && first.bytes().all(|b| b.is_ascii_uppercase());
    ((digits(first) || letter && !rest.is_empty()) && rest.iter().all(|s| digits(s))).then_some(1 + rest.len())
}

/// Entries from the headings the core found, on `pages` only. The title is the translated one, the level comes from the number of the
/// original. A second heading right under one without a number of its own is the rest of a long heading.
pub fn from_titles(map: &ParagraphMap, pages: &PageSet) -> Vec<Entry> {
    struct Heading {
        entry: Entry,
        depth: usize,
        index: usize,
        bottom: f32,
        height: f32,
    }
    let mut headings: Vec<Heading> = Vec::new();
    for (index, p) in map.all().iter().enumerate().filter(|(_, p)| p.heading && pages.has(p.page)) {
        let source = clean_title(&p.source);
        let title = Some(clean_title(&p.translation)).filter(|t| !t.is_empty()).unwrap_or_else(|| source.clone());
        let Some([_, top, _, bottom]) = p.boxes(super::Side::Source).first().copied().filter(|_| !title.is_empty()) else {
            continue;
        };
        let depth = section_depth(&source);
        if let Some(last) = headings.last_mut()
            && depth.is_none()
            && last.index + 1 == index
            && last.entry.page == Some(p.page)
            && (-0.002..last.height.max(0.005)).contains(&(top - last.bottom))
        {
            last.entry.title = format!("{} {title}", last.entry.title);
            last.index = index;
            continue;
        }
        let entry = Entry { title, page: Some(p.page), paragraph: Some(p.id.clone()), ..Default::default() };
        headings.push(Heading { entry, depth: depth.unwrap_or(1), index, bottom, height: bottom - top });
    }
    let mut roots = Vec::new();
    // The open branch, from the root down.
    let mut branch: Vec<(usize, Entry)> = Vec::new();
    let close = |branch: &mut Vec<(usize, Entry)>, roots: &mut Vec<Entry>| {
        if let Some((_, done)) = branch.pop() {
            branch.last_mut().map_or(roots, |(_, parent)| &mut parent.children).push(done);
        }
    };
    for heading in headings {
        while branch.last().is_some_and(|(depth, _)| *depth >= heading.depth) {
            close(&mut branch, &mut roots);
        }
        branch.push((heading.depth, heading.entry));
    }
    while !branch.is_empty() {
        close(&mut branch, &mut roots);
    }
    roots
}

/// A line of horizontal text: its size in points, rounded to a half, and the height of its baseline from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    pub page: usize,
    pub size: f32,
    pub baseline: f32,
    pub text: String,
}

/// Entries from the size of the text, for pages nobody translated: the size most characters have is the one of the body, and a line at
/// least a fifth larger is a heading. Lines of one size right under each other are one heading.
pub fn from_text(lines: &[TextLine]) -> Vec<Entry> {
    const RATIO: f32 = 1.2;
    const LONGEST: usize = 120;
    let mut weights: Vec<(f32, usize)> = Vec::new();
    for line in lines {
        let chars = line.text.chars().count();
        match weights.iter_mut().find(|(size, _)| *size == line.size) {
            Some((_, weight)) => *weight += chars,
            None => weights.push((line.size, chars)),
        }
    }
    let Some((body, _)) = weights.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.total_cmp(&a.0))) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = Vec::new();
    let mut last: Option<&TextLine> = None;
    for line in lines {
        let length = line.text.chars().count();
        let heading = line.size >= body * RATIO && line.size - body >= 1.0 && length <= LONGEST && line.text.chars().any(char::is_alphabetic);
        if !heading {
            last = None;
            continue;
        }
        let title = clean_title(&line.text);
        let goes_on = last.is_some_and(|l| {
            l.page == line.page && (l.size - line.size).abs() < 0.6 && (l.baseline - line.baseline).abs() < line.size * 1.6
        });
        match entries.last_mut() {
            Some(entry) if goes_on && entry.title.chars().count() + length <= LONGEST => entry.title = format!("{} {title}", entry.title),
            _ => entries.push(Entry { title, page: Some(line.page), ..Default::default() }),
        }
        last = Some(line);
    }
    entries
}

/// A chapter or section with its first and last page.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    /// Its place in the tree, "2.4"; "front" for what comes before the first chapter.
    pub id: String,
    pub title: String,
    pub start: usize,
    pub end: usize,
    pub children: Vec<Chapter>,
}

/// Every entry runs up to the next one of its level or above. A page where one ends and the next starts belongs to both. `entries` must
/// come from the original: the translation of a book may have lost its outline.
pub fn chapters(entries: &[Entry], pages: usize) -> Vec<Chapter> {
    let Some(last) = pages.checked_sub(1) else {
        return Vec::new();
    };
    let entries = within(entries, pages);
    let Some(first) = entries.first() else {
        return Vec::new();
    };
    let mut chapters = Vec::new();
    if let Some(start) = first.page.filter(|p| *p > 0) {
        let end = if first.mid_page { start } else { start - 1 };
        chapters.push(Chapter { id: "front".into(), title: FRONT_MATTER.into(), start: 0, end, children: Vec::new() });
    }
    chapters.extend(ranges(&entries, "", last));
    chapters
}

/// Without the entries that point nowhere; their children take their place.
fn within(entries: &[Entry], pages: usize) -> Vec<Entry> {
    let mut kept = Vec::new();
    for entry in entries {
        let children = within(&entry.children, pages);
        if entry.page.is_some_and(|p| p < pages) {
            kept.push(Entry { children, ..entry.clone() });
        } else {
            kept.extend(children);
        }
    }
    kept
}

fn ranges(entries: &[Entry], path: &str, last: usize) -> Vec<Chapter> {
    entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let start = entry.page.unwrap_or(0);
            let end = match entries.get(i + 1).and_then(|next| Some((next.page?, next.mid_page))) {
                None => last.max(start),
                Some((next, _)) if next <= start => start,
                Some((next, true)) => next,
                Some((next, false)) => next - 1,
            };
            let id = if path.is_empty() { i.to_string() } else { format!("{path}.{i}") };
            Chapter { title: entry.title.clone(), start, end, children: ranges(&entry.children, &id, end), id }
        })
        .collect()
}

/// The chapter `page` belongs to; of two that share it, the later one.
pub fn chapter_of(chapters: &[Chapter], page: usize) -> Option<&Chapter> {
    chapters.iter().filter(|c| (c.start..=c.end).contains(&page)).max_by_key(|c| c.start)
}
