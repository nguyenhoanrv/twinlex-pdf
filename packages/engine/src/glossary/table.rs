//! Glossary tables: CSV files with the columns source, target and tgt_lng, as BabelDOC reads them and the app shows them.

use std::io;
use std::path::Path;

use csv::{QuoteStyle, ReaderBuilder, Terminator, WriterBuilder};
use indexmap::IndexMap;

use crate::text::{one_line, strip};

/// Source and target by the source's [`norm`], in the order of the table.
pub type Terms = IndexMap<String, (String, String)>;

/// Two spellings with the same norm are the same term.
pub fn norm(term: &str) -> String {
    one_line(&term.to_lowercase())
}

/// The rows of a table, without the spaces around source and target. Either may be empty.
pub fn read_rows(path: &Path) -> io::Result<Vec<(String, String)>> {
    let content = std::fs::read_to_string(path)?;
    let mut reader = ReaderBuilder::new().flexible(true).from_reader(content.trim_start_matches('\u{feff}').as_bytes());
    let headers = reader.headers().map_err(io::Error::other)?.clone();
    let column = |name| headers.iter().position(|header| header == name);
    let (source, target) = (column("source"), column("target"));
    let field = |row: &csv::StringRecord, column: Option<usize>| strip(column.and_then(|at| row.get(at)).unwrap_or_default()).to_owned();
    reader.records().map(|row| row.map(|row| (field(&row, source), field(&row, target))).map_err(io::Error::other)).collect()
}

/// The terms of a table that have a translation; the last of two rows of the same term counts.
pub fn read_terms(path: &Path) -> io::Result<Terms> {
    let rows = read_rows(path)?.into_iter().filter(|(source, target)| !source.is_empty() && !target.is_empty());
    Ok(rows.map(|row| (norm(&row.0), row)).collect())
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
