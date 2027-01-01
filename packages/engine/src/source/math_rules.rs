//! Keeps fraction bars and root overlines with their formula.
//!
//! TeX draws them as horizontal strokes, which have no height. BabelDOC moves the glyphs of a formula with the translated sentence but leaves
//! such a stroke where it was, striking through whatever text is there now. The same rule drawn as a thin filled rectangle moves with the
//! formula, and looks the same. Only pages that use TeX math fonts are changed.
//!
//! The technique follows `server/utils/math_rules.py` of https://github.com/guaguastandup/zotero-pdf2zh (AGPL-3.0).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use lopdf::{Dictionary, Document, Object};
use regex::bytes::Regex;

use super::content::{self, Operator};

static MATH_FONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|\+)CM(?:MI|SY|EX)\d+").expect("a valid pattern"));
/// Longer strokes are mostly frames of tables and algorithms, which must not be moved along with a formula next to them.
const MAX_LENGTH: f64 = 72.0;
/// How TeX draws one rule.
const RULE: [&[u8]; 6] = [b"d", b"J", b"w", b"m", b"l", b"S"];

fn uses_math_font(document: &Document, resources: &Dictionary) -> bool {
    let Some(fonts) = content::resource(document, resources, b"Font") else { return false };
    fonts.iter().any(|(_, font)| {
        let name = content::dictionary(document, font).and_then(|font| font.get(b"BaseFont").ok());
        matches!(name.map(|name| document.dereference(name)), Some(Ok((_, Object::Name(name)))) if MATH_FONT.is_match(name))
    })
}

/// The rectangle that covers the stroke of the operators [`RULE`], unless they are something else than a short horizontal rule.
fn rule(window: &[Operator<'_>]) -> Option<[f64; 4]> {
    let [dash, cap, width, start, end, _] = window else { return None };
    let is_solid = dash.operands.first()?.iter().all(|byte| matches!(byte, b'[' | b']' | b' '));
    let (height, x, y, end_x, end_y) = (width.number(0)?, start.number(0)?, start.number(1)?, end.number(0)?, end.number(1)?);
    let length = (end_x - x).abs();
    let is_rule = is_solid && cap.number(0)? == 0.0 && height > 0.0 && y == end_y && 4.0 * height < length && length <= MAX_LENGTH;
    is_rule.then(|| [x.min(end_x), y - height / 2.0, length, height])
}

/// The stream with every short rule filled instead of stroked, and how many there were; `None` without any.
fn filled(data: &[u8]) -> Option<(Vec<u8>, usize)> {
    let operators = content::operators(data)?;
    // the fill that looks like the stroke colour; `None` when it cannot be told
    let mut colour: Option<Vec<u8>> = Some(b"0 g".to_vec());
    let mut saved = Vec::new();
    let (mut out, mut copied, mut count) = (Vec::new(), 0, 0);
    for (i, operator) in operators.iter().enumerate() {
        match operator.name {
            b"q" => saved.push(colour.clone()),
            b"Q" => colour = saved.pop().flatten(),
            b"G" | b"RG" | b"K" => colour = Some([&operator.operands.join(&b' ')[..], b" ", &operator.name.to_ascii_lowercase()].concat()),
            b"CS" | b"SC" | b"SCN" | b"gs" => colour = None, // another colour space, or a transparency that may differ between stroke and fill
            b"S" if i >= 5 && operators[i - 5..=i].iter().map(|operator| operator.name).eq(RULE) => {
                let (Some(colour), Some([x, y, width, height])) = (&colour, rule(&operators[i - 5..=i])) else { continue };
                out.extend_from_slice(&data[copied..operators[i - 2].place.start]); // without m, l, S
                out.extend_from_slice(b"q ");
                out.extend_from_slice(colour);
                out.extend_from_slice(format!(" {x} {y:.6} {width:.6} {height} re f Q").as_bytes());
                copied = operator.place.end;
                count += 1;
            }
            _ => {}
        }
    }
    out.extend_from_slice(&data[copied..]);
    (count > 0).then_some((out, count))
}

/// Fills the short rules of `pages` (`None`: all) in place, and returns their number.
pub fn fill(pdf: &Path, pages: Option<&BTreeSet<usize>>) -> anyhow::Result<usize> {
    let mut total = 0;
    content::edit(pdf, pages, |document, resources, data| {
        let (new, count) = uses_math_font(document, resources).then(|| filled(data))??;
        total += count;
        Some(new)
    })?;
    Ok(total)
}
