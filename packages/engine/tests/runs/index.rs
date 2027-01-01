//! The index for questions about the whole book, when the translation of the book changes.

use std::path::Path;
use std::sync::Arc;

use twinlex_engine::book::index::{BookIndex, attach_paragraphs};
use twinlex_engine::book::state::BookState;
use twinlex_engine::book::store::{Work, ensure, load};
use twinlex_engine::cancel::CancellationToken;
use twinlex_engine::embed_model::Embedder;

use crate::books::FakeEmbedder;
use crate::command::Translate;
use crate::documents::Folder;
use crate::stub::Stub;

fn index_of(pdf: &Path, out_dir: &Path, embedder: &Arc<dyn Embedder>) -> BookIndex {
    let cancel = CancellationToken::new();
    ensure(pdf, &Work { out_dir, embedder, report: &|_| {}, cancel: &cancel }).unwrap()
}

#[tokio::test]
async fn the_index_survives_an_append_and_a_rebuild() {
    let whole = tokio::task::spawn_blocking(|| {
        let (paper, provider) = (Folder::paper(), Stub::default().start());
        let embedder: Arc<dyn Embedder> = FakeEmbedder::new();
        Translate::with(&paper, &provider).args(&["--pages", "1-2"]).succeed();
        let first = index_of(&paper.pdf, &paper.out, &embedder);
        assert_eq!(first.meta.book_rev, BookState::read(&paper.out).book_rev);

        Translate::with(&paper, &provider).args(&["--append", "--pages", "3-4"]).succeed();
        assert!(load(&paper.out, &embedder).is_some(), "only files of the translation were replaced");
        let state = BookState::read(&paper.out);
        assert_eq!(state.translated, [1, 2, 3, 4].into());
        let second = index_of(&paper.pdf, &paper.out, &embedder);
        assert!(second.meta.book_rev == state.book_rev && state.book_rev != first.meta.book_rev);
        let found = second.search(&first.chunks[0].text, &[], 1, 1).unwrap();
        assert!(attach_paragraphs(found.hits, &state)[0].translated);

        Translate::with(&paper, &provider).args(&["--rebuild"]).succeed();
        assert_eq!(load(&paper.out, &embedder).unwrap().meta.book_rev, second.meta.book_rev);
    });
    whole.await.unwrap();
}
