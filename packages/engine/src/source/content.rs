//! The content stream of a page, operator by operator, and changing it: what is not touched stays byte for byte.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;

use lopdf::{Dictionary, Document, Object, Stream};

use crate::files::put_in_place;

/// An operator with its operands, and its place in the stream. An inline image is one operator, `BI`.
#[derive(Debug)]
pub struct Operator<'a> {
    pub name: &'a [u8],
    /// An array or a dictionary is one operand.
    pub operands: Vec<&'a [u8]>,
    pub place: Range<usize>,
}

impl Operator<'_> {
    pub fn number(&self, at: usize) -> Option<f64> {
        std::str::from_utf8(self.operands.get(at)?).ok()?.parse().ok()
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn is_delimiter(byte: u8) -> bool {
    matches!(byte, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// More arrays inside each other than any real page has; each takes a part of the stack.
const MAX_DEPTH: usize = 100;

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    /// How many arrays and dictionaries are open.
    depth: usize,
}

impl<'a> Reader<'a> {
    fn skip_space(&mut self) {
        while let Some(&byte) = self.data.get(self.at) {
            if byte == b'%' {
                self.at += self.data[self.at..].iter().position(|byte| matches!(byte, b'\n' | b'\r')).unwrap_or(self.data.len() - self.at);
            } else if is_space(byte) {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    /// The next token: a name, a string, a number or an operator, or a whole array or dictionary. `None` at the end, or at broken syntax.
    fn token(&mut self) -> Option<&'a [u8]> {
        self.skip_space();
        let start = self.at;
        let data = self.data;
        match (data.get(start)?, data.get(start + 1)) {
            (b'(', _) => {
                let mut depth = 0;
                loop {
                    match data.get(self.at)? {
                        b'\\' => self.at += 1,
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    self.at += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            (b'[', _) | (b'<', Some(b'<')) => {
                let close: &[u8] = if data[start] == b'[' { b"]" } else { b">>" };
                self.at += close.len();
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return None;
                }
                loop {
                    self.skip_space();
                    if data.get(self.at..)?.starts_with(close) {
                        break;
                    }
                    self.token()?;
                }
                self.depth -= 1;
                self.at += close.len();
            }
            (b'<', _) => self.at += data[start..].iter().position(|byte| *byte == b'>')? + 1,
            (b')' | b'>' | b']' | b'{' | b'}', _) => return None,
            _ => {
                self.at += 1;
                self.at += data[self.at..].iter().position(|byte| is_space(*byte) || is_delimiter(*byte)).unwrap_or(data.len() - self.at);
            }
        }
        data.get(start..self.at)
    }

    /// Goes behind the `EI` of an inline image whose `BI` was read.
    fn skip_image(&mut self) -> Option<()> {
        while self.token()? != b"ID" {}
        let ends = |at: usize| {
            self.data[at..].starts_with(b"EI") && is_space(self.data[at - 1]) && self.data.get(at + 2).is_none_or(|byte| is_space(*byte))
        };
        self.at = (self.at + 1..self.data.len()).find(|at| ends(*at))? + 2;
        Some(())
    }
}

fn is_operand(token: &[u8]) -> bool {
    matches!(token[0], b'(' | b'<' | b'[' | b'/' | b'+' | b'-' | b'.' | b'0'..=b'9') || matches!(token, b"true" | b"false" | b"null")
}

/// The operators of a content stream; `None` when its syntax is broken.
pub fn operators(data: &[u8]) -> Option<Vec<Operator<'_>>> {
    let mut reader = Reader { data, at: 0, depth: 0 };
    let (mut found, mut operands, mut start) = (Vec::new(), Vec::new(), None);
    loop {
        reader.skip_space();
        if reader.at == data.len() {
            return operands.is_empty().then_some(found);
        }
        let first = *start.get_or_insert(reader.at);
        let token = reader.token()?;
        if is_operand(token) {
            operands.push(token);
            continue;
        }
        if token == b"BI" {
            reader.skip_image()?;
        }
        found.push(Operator { name: token, operands: std::mem::take(&mut operands), place: first..reader.at });
        start = None;
    }
}

/// What `key` of the resources leads to, such as `Font` or `XObject`.
pub fn resource<'a>(document: &'a Document, resources: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    dictionary(document, resources.get(key).ok()?)
}

pub fn dictionary<'a>(document: &'a Document, object: &'a Object) -> Option<&'a Dictionary> {
    match document.dereference(object).ok()?.1 {
        Object::Dictionary(dictionary) => Some(dictionary),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

fn resources(document: &Document, page: lopdf::ObjectId) -> Option<&Dictionary> {
    let mut node = document.get_dictionary(page).ok()?;
    for _ in 0..100 {
        if let Ok(found) = node.get(b"Resources") {
            return dictionary(document, found);
        }
        node = dictionary(document, node.get(b"Parent").ok()?)?;
    }
    None
}

fn content(document: &Document, page: lopdf::ObjectId) -> Result<Vec<u8>, lopdf::Error> {
    let mut joined = Vec::new();
    for id in document.get_page_contents(page) {
        let stream = document.get_object(id)?.as_stream()?;
        joined.extend(if stream.dict.has(b"Filter") { stream.decompressed_content()? } else { stream.content.to_vec() });
        joined.push(b'\n');
    }
    Ok(joined)
}

/// Passes the content stream of each of `pages` (`None`: all) through `change`, which returns the new one where there is one. Returns how
/// many pages changed; the file is written only when some did.
pub fn edit(
    pdf: &Path,
    pages: Option<&BTreeSet<usize>>,
    mut change: impl FnMut(&Document, &Dictionary, &[u8]) -> Option<Vec<u8>>,
) -> anyhow::Result<usize> {
    let mut document = Document::load(pdf)?;
    let mut changed = Vec::new();
    for (index, page) in document.page_iter().enumerate() {
        if pages.is_some_and(|pages| !pages.contains(&index)) {
            continue;
        }
        let Some(resources) = resources(&document, page) else { continue };
        if let Some(new) = change(&document, resources, &content(&document, page)?) {
            changed.push((page, new));
        }
    }
    let count = changed.len();
    for (page, content) in changed {
        let content = document.add_object(Stream::new(Dictionary::new(), content));
        document.get_object_mut(page)?.as_dict_mut()?.set("Contents", content);
    }
    if count > 0 {
        let folder = pdf.parent().unwrap_or(Path::new("."));
        let new = tempfile::NamedTempFile::new_in(folder)?.into_temp_path();
        document.save(&new)?;
        put_in_place(new, pdf)?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(data: &str) -> Option<Vec<(String, usize)>> {
        let text = |name: &[u8]| String::from_utf8_lossy(name).into_owned();
        Some(operators(data.as_bytes())?.iter().map(|found| (text(found.name), found.operands.len())).collect())
    }

    #[test]
    fn operators_come_with_their_operands() {
        let found = names("q 1 0 0 1 -5 .5 cm/F1 12 Tf[(a\\)(b)) 20 <00ff>]TJ % (note\n/P <</A [1 2] /B (>>)>> BDC T* (x)'").unwrap();
        let expected = [("q", 0), ("cm", 6), ("Tf", 2), ("TJ", 1), ("BDC", 2), ("T*", 0), ("'", 1)];
        assert_eq!(found, expected.map(|(name, count)| (name.to_owned(), count)));
    }

    #[test]
    fn an_inline_image_is_one_operator() {
        let data = "q BI /W 1 /H 1 ID \u{1}EIx ( EI Q";
        assert_eq!(names(data).unwrap(), [("q".to_owned(), 0), ("BI".to_owned(), 0), ("Q".to_owned(), 0)]);
        let found = operators(data.as_bytes()).unwrap();
        assert_eq!(&data[found[1].place.clone()], "BI /W 1 /H 1 ID \u{1}EIx ( EI");
    }

    #[test]
    fn a_page_of_brackets_does_not_use_up_the_stack() {
        let nested = |depth: usize| format!("{}{} TJ", "[".repeat(depth), "]".repeat(depth));
        assert_eq!(names(&nested(50)).unwrap(), [("TJ".to_owned(), 1)]);
        assert_eq!(names(&nested(5_000_000)), None);
        assert_eq!(names(&"[ ] TJ ".repeat(200)).unwrap().len(), 200, "one after the other is no depth");
    }

    #[test]
    fn broken_syntax_is_not_guessed() {
        for data in ["(open Tj", "[1 2 TJ", "1 0 ) Tj", "BI /W 1 ID abc", "1 2 3"] {
            assert_eq!(names(data), None, "{data}");
        }
    }
}
