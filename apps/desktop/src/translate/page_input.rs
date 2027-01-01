//! Pages typed by the user: "1-3, 7", with any dash.

use crate::page_set::PageSet;

const HINT: &str = "Dùng dấu phẩy hoặc gạch ngang, ví dụ 1-3, 7.";

/// No text is no pages. The error says what is wrong and how to write it.
pub fn read(text: &str, pages: usize) -> Result<PageSet, String> {
    let clean: String = text.chars().filter(|c| !c.is_whitespace()).map(|c| if "–—".contains(c) { '-' } else { c }).collect();
    let clean = clean.trim_end_matches(',');
    if clean.is_empty() {
        return Ok(PageSet::default());
    }
    let mut ranges = Vec::new();
    for part in clean.split(',') {
        let number = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().unwrap_or(usize::MAX));
        let range = match part.split_once('-') {
            None => number(part).map(|n| (n, n)),
            Some((first, last)) => number(first).zip(number(last)),
        };
        let Some((first, last)) = range else {
            return Err(format!("“{}” không phải số trang. {HINT}", if part.is_empty() { "," } else { part }));
        };
        if first < 1 || last < 1 {
            return Err("Số trang bắt đầu từ 1.".into());
        }
        if last < first {
            return Err(format!("Khoảng {first}-{last} bị ngược. Viết số nhỏ trước, ví dụ {last}-{first}."));
        }
        if last > pages {
            return Err(format!("Trang {last} vượt quá {pages} trang của tài liệu."));
        }
        ranges.push((first - 1, last - 1));
    }
    Ok(ranges.into_iter().collect())
}
