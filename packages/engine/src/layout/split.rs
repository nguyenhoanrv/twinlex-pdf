//! Cuts a box of the layout model into the separate texts it holds.
//!
//! A PDF stores no paragraphs: BabelDOC makes one out of each box of its layout model, and reflows it. When the box holds a numbered list, the
//! items run together into one block of prose; when it holds a chapter number over its title, they become "05RESEARCH". Both are cut here,
//! only where the page itself shows that the line breaks are meant:
//!
//! - a list: at least [`MIN_ITEMS`] lines starting with consecutive numbers, their text in one column. In such a box, a line without a number
//!   also starts its own text when the line above ended although the first word still fitted on it.
//! - a title: a first line that is only a number, above a line that is not.
//!
//! Prose is left alone: a line of a paragraph that happens to start with a number is not followed by the next two numbers in the same column.

use mupdf::pdf::PdfDocument;
use mupdf::{Error, TextPageFlags};

use super::Found;

const MIN_ITEMS: usize = 3;
/// Points.
pub(crate) const COLUMN_TOLERANCE: f64 = 3.0;
const SAME_AREA: f64 = 0.8;

/// Left, top, right, bottom.
pub(crate) type Edges = [f64; 4];

#[derive(Clone, Debug)]
pub(crate) struct Word {
    pub(crate) edges: Edges,
    pub(crate) text: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub(crate) edges: Edges,
    /// From left to right.
    pub(crate) words: Vec<Word>,
}

pub(crate) fn middle([x0, y0, x1, y1]: Edges) -> (f64, f64) {
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

/// The visual lines of `words`, top to bottom.
pub(crate) fn lines_of(mut words: Vec<Word>) -> Vec<Line> {
    words.sort_by(|a, b| middle(a.edges).1.total_cmp(&middle(b.edges).1).then(a.edges[0].total_cmp(&b.edges[0])));
    let mut lines: Vec<Line> = Vec::new();
    for word in words {
        let [x0, y0, x1, y1] = word.edges;
        match lines.last_mut() {
            Some(Line { edges: line, words }) if (y0 + y1) / 2.0 <= line[3] - (line[3] - line[1]) / 4.0 => {
                *line = [line[0].min(x0), line[1].min(y0), line[2].max(x1), line[3].max(y1)];
                words.push(word);
            }
            _ => lines.push(Line { edges: word.edges, words: vec![word] }),
        }
    }
    for line in &mut lines {
        line.words.sort_by(|a, b| a.edges[0].total_cmp(&b.edges[0]).then(a.edges[2].total_cmp(&b.edges[2])).then_with(|| a.text.cmp(&b.text)));
    }
    lines
}

/// The number of `12`, `12.` or `(12)`.
pub(crate) fn marker(text: &str) -> Option<u32> {
    let text = text.strip_prefix('(').unwrap_or(text);
    let text = text.strip_suffix(['.', ')']).unwrap_or(text);
    ((1..=3).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())).then(|| text.parse().ok())?
}

fn is_bare_number(text: &str) -> bool {
    !text.starts_with('(') && !text.ends_with(')') && marker(text).is_some()
}

/// The lines that start an item of a numbered list.
pub(crate) fn item_starts(lines: &[Line]) -> Vec<usize> {
    let numbered: Vec<(usize, u32, f64)> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.words.len() > 1)
        .filter_map(|(i, line)| Some((i, marker(&line.words[0].text)?, line.words[1].edges[0])))
        .collect();
    numbered
        .chunk_by(|a, b| b.1 == a.1 + 1 && (b.2 - a.2).abs() <= COLUMN_TOLERANCE)
        .filter(|run| run.len() >= MIN_ITEMS)
        .flat_map(|run| run.iter().map(|item| item.0))
        .collect()
}

/// Whether the first word of `line` still fitted at the end of `above`, with a line height to spare.
fn ended_early(above: &Line, line: &Line, right: f64) -> bool {
    let Word { edges: [x0, _, x1, _], text } = &line.words[0];
    let goes_on = text.chars().next().is_some_and(char::is_lowercase);
    !goes_on && right - above.edges[2] > (x1 - x0) + (above.edges[3] - above.edges[1])
}

/// The lines that begin a new text, without the first line.
fn cuts(label: &str, lines: &[Line], right: f64) -> Vec<usize> {
    if label == "title" {
        let number_first = lines.len() > 1 && lines[0].words.len() == 1 && is_bare_number(&lines[0].words[0].text);
        return if number_first && !is_bare_number(&lines[1].words[0].text) { vec![1] } else { Vec::new() };
    }
    let starts = item_starts(lines);
    let Some(&first) = starts.first() else { return Vec::new() };
    (1..lines.len()).filter(|i| starts.contains(i) || (*i > first && ended_early(&lines[i - 1], &lines[*i], right))).collect()
}

/// The boxes `found` is cut into, top to bottom; empty when it holds one text. `words` are those of the page.
fn parts_of(found: &Found, words: &[Word]) -> Vec<Edges> {
    if !matches!(found.label, "plain text" | "title") {
        return Vec::new();
    }
    let [left, top, right, bottom] = found.edges.map(f64::from);
    let is_inside = |word: &&Word| {
        let (x, y) = middle(word.edges);
        left <= x && x <= right && top <= y && y <= bottom
    };
    let lines = lines_of(words.iter().filter(is_inside).cloned().collect());
    let right = lines.iter().fold(right, |right, line| right.max(line.edges[2]));
    let cuts = cuts(found.label, &lines, right);
    if cuts.is_empty() {
        return Vec::new();
    }
    // neighbours meet halfway between their lines, so that no character falls into two boxes
    let mut edges = vec![top.min(lines[0].edges[1])];
    edges.extend(cuts.iter().map(|&i| (lines[i - 1].edges[3] + lines[i].edges[1]) / 2.0));
    edges.push(bottom.max(lines[lines.len() - 1].edges[3]));
    let bounds: Vec<usize> = std::iter::once(0).chain(cuts).chain([lines.len()]).collect();
    let part = |(n, range): (usize, &[usize])| {
        let x = lines[range[0]..range[1]].iter().fold(f64::INFINITY, |x, line| x.min(line.edges[0])) - 1.0;
        [x, edges[n], right, edges[n + 1]]
    };
    bounds.windows(2).enumerate().map(part).collect()
}

/// Whether two boxes cover nearly the same area.
fn same_area(a: &[f32; 4], b: &[f32; 4]) -> bool {
    let (a, b) = (a.map(f64::from), b.map(f64::from));
    let overlap = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let area = |edges: Edges| (edges[2] - edges[0]) * (edges[3] - edges[1]);
    let all = area(a) + area(b) - overlap;
    all > 0.0 && overlap / all >= SAME_AREA
}

fn split(found: &mut Vec<Found>, words: &[Word]) {
    let (mut kept, mut cut) = (Vec::new(), Vec::new());
    for whole in found.drain(..) {
        let parts = parts_of(&whole, words);
        if parts.is_empty() {
            kept.push(whole);
        } else {
            kept.extend(parts.into_iter().map(|part| Found { edges: part.map(|v| v as f32), ..whole.clone() }));
            cut.push(whole);
        }
    }
    // the model may give one area twice, under two labels: the copy left whole would gather the items again
    kept.retain(|one| !cut.iter().any(|whole| same_area(&one.edges, &whole.edges)));
    *found = kept;
}

/// Cuts the boxes `found` on a page; nothing happens on a page shown turned, whose boxes are of the page as it is without that.
pub fn split_lists(document: &PdfDocument, page: u32, found: &mut Vec<Found>) -> Result<(), Error> {
    let page = document.load_pdf_page(page as i32)?;
    if page.rotation()? != 0 {
        return Ok(());
    }
    let flags = TextPageFlags::PRESERVE_LIGATURES | TextPageFlags::PRESERVE_WHITESPACE | TextPageFlags::USE_CID_FOR_UNKNOWN_UNICODE;
    let word = |word: mupdf::TextWord| {
        let b = word.bounds;
        Word { edges: [b.x0, b.y0, b.x1, b.y1].map(f64::from), text: word.text }
    };
    let words: Vec<Word> = page.to_text_page(flags)?.words().into_iter().map(word).collect();
    split(found, &words);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: [f32; 4] = [50.0, 90.0, 400.0, 300.0];

    fn words_at(lines: &[&str], size: f64, step: f64) -> Vec<Word> {
        let mut out = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let y = 100.0 + i as f64 * step;
            let mut put = |x: f64, text: &str| {
                let end = x + text.chars().count() as f64 * size / 2.0;
                out.push(Word { edges: [x, y, end, y + size], text: text.into() });
                end
            };
            // a tab puts what follows in the text column
            let (head, tail) = line.split_once('\t').map_or((None, *line), |(head, tail)| (Some(head), tail));
            if let Some(head) = head.filter(|head| !head.is_empty()) {
                put(60.0, head);
            }
            let mut x = if head.is_some() { 80.0 } else { 60.0 };
            for word in tail.split(' ') {
                x = put(x, word) + size / 2.0;
            }
        }
        out
    }

    fn words(lines: &[&str]) -> Vec<Word> {
        words_at(lines, 10.0, 16.0)
    }

    fn found(label: &'static str, edges: [f32; 4]) -> Found {
        Found { edges, confidence: 0.9, label }
    }

    fn texts(parts: &[Edges], words: &[Word]) -> Vec<String> {
        let inside = |part: &Edges| words.iter().filter(|word| (part[1]..part[3]).contains(&middle(word.edges).1)).map(|word| &word.text[..]).collect::<Vec<_>>();
        parts.iter().map(|part| inside(part).join(" ")).collect()
    }

    const LIST: [&str; 4] = ["1\tDesk research for the team", "2\tSecondary research", "\tExtra: guidelines", "3\tAutoethnography"];

    #[test]
    fn a_numbered_list_is_cut_by_item() {
        let list = words(&LIST);
        let parts = parts_of(&found("plain text", BOX), &list);
        assert_eq!(
            texts(&parts, &list),
            ["1 Desk research for the team", "2 Secondary research", "Extra: guidelines", "3 Autoethnography"]
        );
        assert!(parts.windows(2).all(|pair| pair[0][3] == pair[1][1]), "the boxes meet and do not overlap");
    }

    #[test]
    fn a_wrapped_item_stays_whole() {
        let list = words(&["1\tDefine the problem and describe the decision to be", "\taddressed here", "2\tDefine them", "3\tEvaluate them"]);
        let parts = parts_of(&found("plain text", [50.0, 90.0, 330.0, 300.0]), &list);
        assert!(texts(&parts, &list)[0].ends_with("to be addressed here"));
    }

    #[test]
    fn prose_is_left_whole() {
        let prose = ["The study ran in three waves and in", "2019 it reached the second school where", "2020 was lost to the pandemic so the last"];
        assert!(parts_of(&found("plain text", BOX), &words(&prose)).is_empty());
        let two = ["1\tOne", "2\tTwo", "and some text that follows it"];
        assert!(parts_of(&found("plain text", BOX), &words(&two)).is_empty(), "three numbers make a list");
        assert!(parts_of(&found("figure", BOX), &words(&LIST)).is_empty(), "only boxes of text are cut");
    }

    #[test]
    fn a_chapter_number_is_cut_from_its_title() {
        let area = [50.0, 90.0, 500.0, 300.0];
        let chapter = words_at(&["05", "RESEARCH METHODS"], 40.0, 60.0);
        assert_eq!(texts(&parts_of(&found("title", area), &chapter), &chapter), ["05", "RESEARCH METHODS"]);
        assert!(parts_of(&found("title", area), &words(&["Service design", "methods"])).is_empty());
    }

    #[test]
    fn a_second_box_over_the_same_list_is_dropped() {
        let list = words(&["1\tMethod", "2\tMethod", "3\tMethod"]);
        let area = [55.0, 95.0, 200.0, 150.0];
        let mut boxes = vec![found("abandon", area), found("plain text", area)];
        split(&mut boxes, &list);
        assert_eq!(boxes.iter().map(|one| one.label).collect::<Vec<_>>(), ["plain text"; 3]);
    }
}
