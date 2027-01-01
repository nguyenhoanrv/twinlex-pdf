//! Searchable scans whose hidden text was drawn before the picture that covers it. BabelDOC puts the translation in the place of that text, so
//! nobody would see it.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use lopdf::{Dictionary, Document, Object};
use mupdf::{ColorParams, Colorspace, Device, Error, Image, Matrix, NativeDevice, Rect, StrokeState, Text};

use super::content::{self, Operator};
use crate::file_errors::open_pdf;

#[derive(Clone, Copy, PartialEq)]
enum Drawn {
    Text,
    HiddenText,
    /// A picture over more than half of the page.
    Cover,
}

struct Watcher {
    page: Rect,
    drawn: Arc<Mutex<Vec<Drawn>>>,
}

impl Watcher {
    fn note(&self, drawn: Drawn) {
        self.drawn.lock().unwrap_or_else(PoisonError::into_inner).push(drawn);
    }
}

impl NativeDevice for Watcher {
    fn fill_text(&mut self, _: &Text, _: Matrix, _: &Colorspace, _: &[f32], _: f32, _: ColorParams) {
        self.note(Drawn::Text);
    }
    fn stroke_text(&mut self, _: &Text, _: &StrokeState, _: Matrix, _: &Colorspace, _: &[f32], _: f32, _: ColorParams) {
        self.note(Drawn::Text);
    }
    fn clip_text(&mut self, _: &Text, _: Matrix, _: Rect) {
        self.note(Drawn::Text);
    }
    fn clip_stroke_text(&mut self, _: &Text, _: &StrokeState, _: Matrix, _: Rect) {
        self.note(Drawn::Text);
    }
    fn ignore_text(&mut self, _: &Text, _: Matrix) {
        self.note(Drawn::HiddenText);
    }
    fn fill_image(&mut self, _: &Image, place: Matrix, _: f32, _: ColorParams) {
        let area = |r: &Rect| (r.width() * r.height()).max(0.0);
        let seen = Rect::new(0.0, 0.0, 1.0, 1.0).transform(&place).intersect(&self.page);
        if seen.is_valid() && area(&seen) > 0.5 * area(&self.page) {
            self.note(Drawn::Cover);
        }
    }
}

/// The pages, of `pages` (`None`: all), whose whole text is hidden and lies under a picture.
pub fn buried(pdf: &Path, pages: Option<&BTreeSet<usize>>) -> Result<BTreeSet<usize>, Error> {
    let document = open_pdf(pdf)?;
    let mut found = BTreeSet::new();
    for index in 0..document.page_count()? as usize {
        if pages.is_some_and(|pages| !pages.contains(&index)) {
            continue;
        }
        let page = document.load_page(index as i32)?;
        let drawn = Arc::new(Mutex::new(Vec::new()));
        page.run(&Device::from_native(Watcher { page: page.bounds()?, drawn: drawn.clone() })?, &Matrix::IDENTITY)?;
        let drawn = drawn.lock().unwrap_or_else(PoisonError::into_inner);
        let (text, cover) = (drawn.iter().position(|d| *d == Drawn::HiddenText), drawn.iter().rposition(|d| *d == Drawn::Cover));
        if !drawn.contains(&Drawn::Text) && text.zip(cover).is_some_and(|(text, cover)| cover > text) {
            found.insert(index);
        }
    }
    Ok(found)
}

/// What may start a group of operators that is drawn before the text.
const MOVABLE: [&[u8]; 7] = [b"q", b"Do", b"BMC", b"BDC", b"EMC", b"MP", b"DP"];

/// Without the `q` ... `Q` that wraps all of the operators.
fn without_frame<'a, 'b>(operators: &'a [Operator<'b>]) -> &'a [Operator<'b>] {
    let mut depth = 0;
    for (i, operator) in operators.iter().enumerate() {
        match operator.name {
            b"q" => depth += 1,
            b"Q" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return if i > 0 && i == operators.len() - 1 { without_frame(&operators[1..i]) } else { operators };
        }
    }
    operators
}

/// The stream with the groups that draw text after all others; `None` when that changes nothing, or the page changes its coordinates or state
/// in between, so that another order would draw it differently.
fn text_last(document: &Document, resources: &Dictionary, data: &[u8]) -> Option<Vec<u8>> {
    let all = content::operators(data)?;
    let operators = without_frame(&all);
    let (mut groups, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, operator) in operators.iter().enumerate() {
        match operator.name {
            b"q" | b"BT" => depth += 1,
            b"Q" | b"ET" => depth -= 1,
            _ => {}
        }
        if depth == 0 || i + 1 == operators.len() {
            groups.push(&operators[start..=i]);
            start = i + 1;
        }
    }
    let pictures = content::resource(document, resources, b"XObject");
    let is_form = |name: &[u8]| {
        let object = pictures.and_then(|objects| objects.get(name.strip_prefix(b"/")?).ok());
        object
            .and_then(|object| content::dictionary(document, object)?.get(b"Subtype").ok())
            .is_some_and(|kind| matches!(kind, Object::Name(name) if name == b"Form"))
    };
    let draws_text = |group: &&[Operator<'_>]| {
        group.iter().any(|operator| operator.name == b"BT" || (operator.name == b"Do" && operator.operands.first().is_some_and(|name| is_form(name))))
    };
    let first = groups.iter().position(|group| draws_text(group))?;
    if groups[first..].iter().any(|group| !draws_text(group) && !MOVABLE.contains(&group[0].name)) {
        return None;
    }
    let mut ordered = groups.clone();
    ordered.sort_by_key(draws_text); // stable: others first, then text
    if ordered.iter().zip(&groups).all(|(a, b)| a[0].place == b[0].place) {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    for group in ordered {
        out.extend_from_slice(&data[group[0].place.start..group[group.len() - 1].place.end]);
        out.push(b'\n');
    }
    Some(out)
}

/// Draws the hidden text of `pages` (from [`buried`]) after the pictures, in place. Returns how many pages changed.
pub fn lift(pdf: &Path, pages: &BTreeSet<usize>) -> anyhow::Result<usize> {
    content::edit(pdf, Some(pages), text_last)
}
