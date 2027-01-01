//! Glossary tables: CSV files with the columns source, target and tgt_lng, as BabelDOC reads them and the app shows them.

use std::io;
use std::path::Path;

use babeldoc_engine::stages::translation::glossary::{Glossary, GlossaryEntry};
use csv::{QuoteStyle, ReaderBuilder, Terminator, WriterBuilder};
use indexmap::IndexMap;

use crate::text::{one_line, strip};

/// Source and target by the source's [`norm`], in the order of the table.
pub type Terms = IndexMap<String, (String, String)>;

/// Two spellings with the same norm are the same term.
pub fn norm(term: &str) -> String {
    one_line(&term.to_lowercase())
}

/// The rows of a table, as they are written: source, target and language. A column may be missing.
fn records(table: &str) -> io::Result<Vec<[String; 3]>> {
    let mut reader = ReaderBuilder::new().flexible(true).from_reader(table.trim_start_matches('\u{feff}').as_bytes());
    let headers = reader.headers().map_err(io::Error::other)?.clone();
    let columns = ["source", "target", "tgt_lng"].map(|name| headers.iter().position(|header| header == name));
    let fields = |row: csv::StringRecord| columns.map(|column| column.and_then(|at| row.get(at)).unwrap_or_default().to_owned());
    reader.records().map(|row| row.map(fields).map_err(io::Error::other)).collect()
}

/// The rows of a table, without the spaces around source and target. Either may be empty.
pub fn read_rows(path: &Path) -> io::Result<Vec<(String, String)>> {
    let rows = records(&std::fs::read_to_string(path)?)?;
    Ok(rows.into_iter().map(|[source, target, _]| (strip(&source).to_owned(), strip(&target).to_owned())).collect())
}

/// The table for BabelDOC, which takes the rows for Vietnamese and those without a language. A table without the two columns is refused: it
/// would count as empty, and the whole document would be translated without the user's terms.
pub fn for_babeldoc(path: &Path) -> io::Result<Glossary> {
    let table = std::fs::read_to_string(path)?;
    let header = table.trim_start_matches('\u{feff}').lines().next().unwrap_or_default();
    if !["source", "target"].iter().all(|name| header.split(',').any(|column| column.trim_matches('"') == *name)) {
        let message = format!("dòng đầu phải là source,target hoặc source,target,tgt_lng, cách nhau bằng dấu phẩy; file này có: {header}");
        return Err(io::Error::new(io::ErrorKind::InvalidData, message));
    }
    let rows = records(&table)?;
    let is_wanted = |lang: &str| matches!(strip(lang).to_lowercase().as_str(), "" | "vi");
    let entries = rows.into_iter().filter(|[_, _, lang]| is_wanted(lang)).map(|[source, target, _]| GlossaryEntry::new(source, target));
    Glossary::new(path.file_stem().unwrap_or_default().to_string_lossy(), entries.collect()).map_err(io::Error::other)
}

/// The terms of a table that have a translation; the last of two rows of the same term counts.
pub fn terms_of(table: &str) -> io::Result<Terms> {
    let rows = records(table)?.into_iter().map(|[source, target, _]| (strip(&source).to_owned(), strip(&target).to_owned()));
    Ok(rows.filter(|(source, target)| !source.is_empty() && !target.is_empty()).map(|row| (norm(&row.0), row)).collect())
}

/// The terms of a table that have a translation, all of them in the order of the table.
pub fn read_terms_in_order(path: &Path) -> io::Result<Vec<(String, String)>> {
    Ok(read_rows(path)?.into_iter().filter(|(source, target)| !source.is_empty() && !target.is_empty()).collect())
}

pub fn read_terms(path: &Path) -> io::Result<Terms> {
    terms_of(&std::fs::read_to_string(path)?)
}

pub fn write_rows<'a>(path: &Path, rows: impl IntoIterator<Item = &'a (String, String)>) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut writer = WriterBuilder::new().terminator(Terminator::CRLF).quote_style(QuoteStyle::Necessary).from_path(path)?;
    writer.write_record(["source", "target", "tgt_lng"])?;
    for (source, target) in rows {
        writer.write_record([source, target, "vi"])?;
    }
    writer.flush()
}

/// Adds the terms of the table `new` to those of `book`, whose translations stay, and writes all of them to `out`, which may be one of the two.
pub fn add_terms(book: &Path, new: &Path, out: &Path) -> io::Result<()> {
    let mut all = Terms::new();
    for (key, row) in read_terms(book)?.into_iter().chain(read_terms(new)?) {
        all.entry(key).or_insert(row);
    }
    write_rows(out, all.values())
}
