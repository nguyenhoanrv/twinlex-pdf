//! Lists of references: each entry looks as in the source, with its links.

use mupdf::pdf::{LinkAction, PdfAction, PdfLink};
use mupdf::{Rect, Size};

use crate::command::Translate;
use crate::documents::{Folder, open};
use crate::drawing::page_swap::{add_links, links};
use crate::server::Writer;
use crate::stub::Stub;

/// The model leaves most entries as they are, and BabelDOC then leaves them where they were.
#[test]
fn entries_that_stay_as_they_were_keep_their_links() {
    const TEXT: [&str; 3] = [
        "The routing network reads the whole page first, and then decides which of the experts translates a block.",
        "All of the experts share their first layers, so that the model stays small enough for an ordinary computer.",
        "Earlier systems translated each line on its own, and lost the words that belong to the line before it.",
    ];
    const ENTRIES: [&str; 4] = [
        "[1] Jimmy Lei Ba, Jamie Ryan Kiros, and Geoffrey Hinton. Layer normalization. Journal of Layers, 2016.",
        "[2] Dzmitry Bahdanau and Kyunghyun Cho. Neural machine translation by jointly learning to align. Journal, 2014.",
        "[3] Denny Britz, Anna Goldie, and Quoc Le. Massive exploration of translation architectures. Journal, 2017.",
        "[4] Jianpeng Cheng, Li Dong, and Mirella Lapata. Long memory networks for machine reading. Journal, 2016.",
    ];
    let mut writer = Writer::new(1, Size::new(612.0, 792.0));
    writer.text(72.0, 90.0, "5 Discussion", "tibo", 14.0);
    for (row, line) in TEXT.iter().enumerate() {
        writer.text(72.0, 120.0 + 13.0 * row as f32, line, "tiro", 10.0);
    }
    writer.text(72.0, 200.0, "References", "tibo", 14.0);
    let mut targets = Vec::new();
    for (row, entry) in ENTRIES.iter().enumerate() {
        let y = 230.0 + 24.0 * row as f32;
        writer.text(72.0, y, entry, "tiro", 10.0);
        let action = LinkAction::Action(PdfAction::Uri(format!("https://example.org/{row}")));
        targets.push(PdfLink { bounds: Rect::new(90.0, y - 9.0, 200.0, y + 2.0), action });
    }
    let mut page = writer.document.load_pdf_page(0).unwrap();
    assert_eq!(add_links(&mut writer.document, &mut page, &targets), 0);

    let (folder, provider) = (Folder::of("references", &writer.document), Stub { keeps: Some("Journal"), ..Stub::default() }.start());
    Translate::with(&folder, &provider).succeed();
    let results = folder.results();
    let (text, retouched) = (results.text(), results.result()["retouch"].clone());
    assert_eq!(links(&open(&results.translated()).load_pdf_page(0).unwrap()).unwrap().len(), ENTRIES.len(), "{retouched} {text}");
    assert!(ENTRIES.iter().all(|entry| text.contains(&entry[..30])), "{text}");
}
