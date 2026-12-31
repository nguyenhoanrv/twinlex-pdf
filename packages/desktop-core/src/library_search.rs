//! Full-text search in the paragraphs of every document in the library (the ⌘K palette). Read-only.
//!
//! A query typed without any diacritic matches text with or without them; a query with diacritics matches them exactly. The same rules are in
//! `src/palette/find-match.ts`, and both run the cases of `src/palette/fold-cases.json`.

use crate::backend::{Backend, blocking};
use crate::recents::RecentEntry;
use crate::sidecar_files::{self};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Text kept in memory between keystrokes; past this, documents are read again on each search.
const MAX_CACHED_BYTES: usize = 64 * 1024 * 1024;
const BEFORE: usize = 24;
const AFTER: usize = 66;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct SearchHit {
    pub pdf: String,
    pub page: u32,
    pub paragraph_id: String,
    /// `src` or `dst`: the side the words were found on.
    pub side: &'static str,
    pub before: String,
    pub hit: String,
    pub after: String,
}

struct Paragraph {
    id: String,
    page: u32,
    src: String,
    dst: String,
}

struct Cached {
    modified: Option<SystemTime>,
    rows: Arc<Vec<Paragraph>>,
    size: usize,
}

#[derive(Default)]
pub struct SearchCache(Mutex<HashMap<PathBuf, Cached>>);

impl SearchCache {
    fn paragraphs(&self, dir: &Path) -> Option<Arc<Vec<Paragraph>>> {
        let modified = std::fs::metadata(dir.join(sidecar_files::PARAGRAPHS_FILE)).and_then(|m| m.modified()).ok();
        if let Some(cached) = self.0.lock().unwrap().get(dir)
            && cached.modified == modified
        {
            return Some(cached.rows.clone());
        }
        let map = sidecar_files::load_map_file(dir).ok()??;
        let text = |p: &serde_json::Value, key: &str| p.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let rows: Vec<Paragraph> = map
            .get("paragraphs")?
            .as_array()?
            .iter()
            .filter_map(|p| {
                Some(Paragraph {
                    id: p.get("id")?.as_str()?.to_string(),
                    page: u32::try_from(p.get("page")?.as_u64()?).ok()?,
                    src: text(p, "src_text"),
                    dst: text(p, "dst_text"),
                })
            })
            .collect();
        let size = rows.iter().map(|p| p.src.len() + p.dst.len() + p.id.len()).sum();
        let rows = Arc::new(rows);
        let mut cache = self.0.lock().unwrap();
        cache.remove(dir);
        if cache.values().map(|c| c.size).sum::<usize>() + size <= MAX_CACHED_BYTES {
            cache.insert(dir.to_path_buf(), Cached { modified, rows: rows.clone(), size });
        }
        Some(rows)
    }
}

/// Lower case, one space for every run of white space; `strip` also drops diacritics. Each output char remembers the byte range of
/// the input it came from.
fn fold(text: &str, strip: bool) -> (Vec<char>, Vec<(usize, usize)>) {
    let mut out = Vec::with_capacity(text.len());
    let mut from: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        // one user-visible letter: the base char and the combining marks after it
        let mut end = start + c.len_utf8();
        while let Some(&(at, mark)) = chars.peek() {
            if !is_combining_mark(mark) {
                break;
            }
            end = at + mark.len_utf8();
            chars.next();
        }
        if c.is_whitespace() {
            if out.last() != Some(&' ') {
                out.push(' ');
                from.push((start, end));
            }
            continue;
        }
        let cluster = &text[start..end];
        let folded: Vec<char> = if strip {
            // Latin marks only: the voicing marks of Japanese kana make a different letter
            cluster
                .nfd()
                .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
                .nfc()
                .flat_map(char::to_lowercase)
                .map(|c| if c == 'đ' { 'd' } else { c })
                .collect()
        } else {
            cluster.nfc().flat_map(char::to_lowercase).collect()
        };
        for c in folded {
            out.push(c);
            from.push((start, end));
        }
    }
    (out, from)
}

pub struct Query {
    needle: Vec<char>,
    strip: bool,
}

impl Query {
    pub fn new(raw: &str) -> Option<Query> {
        let raw = raw.trim();
        // Japanese voicing marks are combining marks too, so "has diacritics" only looks at the Latin ones
        let accented = raw.nfd().any(|c| ('\u{300}'..='\u{36f}').contains(&c)) || raw.contains(['đ', 'Đ']);
        let (needle, _) = fold(raw, !accented);
        (!needle.is_empty()).then_some(Query { needle, strip: !accented })
    }

    /// Byte range of the first match in `text`.
    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        let (hay, from) = fold(text, self.strip);
        let at = hay.windows(self.needle.len()).position(|w| w == self.needle)?;
        Some((from[at].0, from[at + self.needle.len() - 1].1))
    }

    /// Byte ranges of every match in `text`, in order. Matches do not overlap.
    pub fn find_all(&self, text: &str) -> Vec<(usize, usize)> {
        let (hay, from) = fold(text, self.strip);
        let mut found = Vec::new();
        let mut at = 0;
        while let Some(window) = hay.get(at..at + self.needle.len()) {
            if window == self.needle {
                found.push((from[at].0, from[at + self.needle.len() - 1].1));
                at += self.needle.len();
            } else {
                at += 1;
            }
        }
        found
    }
}

/// The match with a little of the line around it, on one line.
pub fn snippet(text: &str, start: usize, end: usize) -> (String, String, String) {
    let flat = |s: &str| s.replace(['\n', '\r', '\t'], " ");
    let head = &text[..start];
    let skip = head.chars().count().saturating_sub(BEFORE);
    let before = format!("{}{}", if skip > 0 { "…" } else { "" }, head.chars().skip(skip).collect::<String>());
    let after: String = text[end..].chars().take(AFTER).collect();
    (flat(&before), flat(&text[start..end]), flat(&after))
}

/// The first `limit` paragraphs that contain `query`, in library order. The translation is looked at first.
pub fn search(entries: &[RecentEntry], cache: &SearchCache, query: &str, limit: usize) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    let Some(query) = Query::new(query) else { return hits };
    for e in entries {
        if hits.len() >= limit {
            break;
        }
        let dir = PathBuf::from(&e.out_dir);
        let Ok(dir) = sidecar_files::check_out_dir(&e.out_dir, [dir]) else { continue };
        let Some(rows) = cache.paragraphs(&dir) else { continue };
        for p in rows.iter() {
            let found = query.find(&p.dst).map(|at| ("dst", &p.dst, at)).or_else(|| query.find(&p.src).map(|at| ("src", &p.src, at)));
            let Some((side, text, (start, end))) = found else { continue };
            let (before, hit, after) = snippet(text, start, end);
            hits.push(SearchHit { pdf: e.pdf.clone(), page: p.page, paragraph_id: p.id.clone(), side, before, hit, after });
            if hits.len() >= limit {
                break;
            }
        }
    }
    hits
}

impl Backend {
    pub async fn search_library(&self, query: String, limit: usize) -> Result<Vec<SearchHit>, String> {
        let app = self.clone();
        blocking(move || Ok(search(&app.trusted_recents(), &app.search, &query, limit.min(50)))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recents;
    use crate::library_notes::tests::entry;
    use std::fs;

    #[test]
    fn matches_like_the_palette() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../../apps/desktop/src/palette/fold-cases.json")).unwrap();
        for case in cases {
            let text = case["text"].as_str().unwrap();
            let query = case["query"].as_str().unwrap();
            let got = Query::new(query).and_then(|q| q.find(text)).map(|(a, b)| &text[a..b]);
            assert_eq!(got, case["hit"].as_str(), "{text:?} / {query:?}");
        }
    }

    #[test]
    fn decomposed_text_matches_too() {
        let text: String = "Định tuyến".nfd().collect();
        let (a, b) = Query::new("định").unwrap().find(&text).unwrap();
        assert_eq!(text[a..b].nfc().collect::<String>(), "Định");
    }

    #[test]
    fn finds_every_match_in_order() {
        let text = "Định tuyến, DINH vị, định";
        let all: Vec<&str> = Query::new("dinh").unwrap().find_all(text).into_iter().map(|(a, b)| &text[a..b]).collect();
        assert_eq!(all, ["Định", "DINH", "định"]);
        assert_eq!(Query::new("aa").unwrap().find_all("aaaaa"), [(0, 2), (2, 4)]);
        assert!(Query::new("dài hơn cả đoạn").unwrap().find_all("dài").is_empty());
    }

    #[test]
    fn searches_both_sides_stops_at_the_limit_and_skips_unreadable_documents() {
        let root = std::env::temp_dir().join(format!("twinlex-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let doc = |name: &str, map: &str| {
            let dir = root.join(format!("{name}-vi"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("result.json"), r#"{"status":"ok"}"#).unwrap();
            fs::write(dir.join("paragraphs.json"), map).unwrap();
            entry(&root.join(format!("{name}.pdf")), &dir)
        };
        let map = r#"{"version":1,"paragraphs":[{"id":"p1","page":2,"src_text":"Sparse routing","dst_text":"Định tuyến thưa"},{"id":"p2","page":3,"src_text":"routing again","dst_text":"lần nữa"}]}"#;
        let entries = [doc("broken", "{"), doc("a", map)];
        let cache = SearchCache::default();

        let hits = search(&entries, &cache, "routing", 10);
        assert_eq!(hits.iter().map(|h| (h.side, h.page)).collect::<Vec<_>>(), [("src", 2), ("src", 3)]);
        assert_eq!((hits[0].before.as_str(), hits[0].hit.as_str()), ("Sparse ", "routing"));
        assert_eq!(search(&entries, &cache, "tuyen", 10)[0].side, "dst");
        assert_eq!(search(&entries, &cache, "routing", 1).len(), 1);
        assert!(search(&entries, &cache, "  ", 10).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    /// Timing on a real library, run by hand: `TWINLEX_BENCH_RECENTS=<recents.json> cargo test --lib library_search -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a real library"]
    fn time_on_a_real_library() {
        let path = std::env::var("TWINLEX_BENCH_RECENTS").expect("TWINLEX_BENCH_RECENTS");
        let entries = recents::read_recents(Path::new(&path));
        let cache = SearchCache::default();
        for (label, query) in [("first", "yêu cầu"), ("again", "yêu cầu"), ("no accents", "nghiep vu"), ("nothing found", "zzzzqqq")] {
            let start = std::time::Instant::now();
            let hits = search(&entries, &cache, query, 6).len();
            println!("{label}: {hits} hits in {:?} over {} documents", start.elapsed(), entries.len());
        }
    }
}
