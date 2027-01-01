//! The index of a book and the search over it, with a stand-in for the embedding model.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::timeout;

use super::books::{Book, FakeEmbedder, LAYOUT, Page, SCAN_BOX, WHOLE, block_box, normalize, text_of, write_pdf};
use crate::book::bm25::words;
use crate::book::cache::BookIndexes;
use crate::book::chunks::{MAX_CHARS, Source, extract, of_page};
use crate::book::index::{BookIndex, attach_paragraphs};
use crate::book::state::BookState;
use crate::book::store::{self, FOLDER, POINTER, Work, source_sha256};
use crate::book::{BookError, Progress, Stage};
use crate::cancel::CancellationToken;
use crate::embed_model::Embedder;
use crate::out_dir::read_map;

const SOON: Duration = Duration::from_secs(20);

/// A way to make an index: [`store::build`] or [`store::ensure`].
type Make = fn(&Path, &Work<'_>) -> Result<BookIndex, BookError>;

async fn make_until(make: Make, pdf: &Path, out: &Path, embedder: &Arc<FakeEmbedder>, cancel: &CancellationToken) -> Result<BookIndex, BookError> {
    let (pdf, out_dir, cancel) = (pdf.to_owned(), out.to_owned(), cancel.clone());
    let embedder: Arc<dyn Embedder> = embedder.clone();
    spawn_blocking(move || make(&pdf, &Work { out_dir: &out_dir, embedder: &embedder, report: &|_| {}, cancel: &cancel })).await.unwrap()
}

async fn make(make: Make, book: &Book, embedder: &Arc<FakeEmbedder>) -> BookIndex {
    make_until(make, &book.pdf, &book.out, embedder, &CancellationToken::new()).await.unwrap()
}

async fn build(book: &Book) -> BookIndex {
    make(store::build, book, &FakeEmbedder::new()).await
}

fn load(out: &Path, embedder: Arc<FakeEmbedder>) -> Option<BookIndex> {
    store::load(out, &(embedder as Arc<dyn Embedder>))
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

// ---------- passages and their places

#[test]
fn passages_lie_where_the_paragraph_map_has_them() {
    let book = Book::new("1-3");
    let found = extract(&book.pdf, &BookState::read(&book.out)).unwrap();
    assert_eq!((found.page_count, &found.skipped[..]), (5, &[4][..]));
    let chunk = |key: &str| found.chunks.iter().find(|chunk| chunk.text == text_of(key));
    for (at, (crop, _, blocks)) in LAYOUT.iter().enumerate() {
        for (x, y, key) in *blocks {
            let chunk = chunk(key).unwrap();
            assert_eq!((chunk.page as usize, chunk.source), (at + 1, Source::Pdf));
            let wanted = normalize(block_box(*x, *y, &text_of(key)), *crop);
            assert!(chunk.area.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.01), "{key}: {:?}, wanted {wanted:?}", chunk.area);
        }
    }
    let scan = chunk("p3").unwrap();
    assert_eq!((scan.page, scan.source, scan.area), (3, Source::Ocr, SCAN_BOX));
    assert!(chunk("p4").is_none());
}

#[test]
fn short_blocks_are_merged_and_long_ones_cut_between_sentences() {
    let short = [("alpha ".repeat(10), [0.1, 0.1, 0.2, 0.2]), ("beta ".repeat(40), [0.3, 0.3, 0.4, 0.4])];
    let merged = of_page(7, short, Source::Pdf);
    assert_eq!((merged.len(), merged[0].area, merged[0].id.as_str()), (1, [0.1, 0.1, 0.4, 0.4], "c7-1"));
    let long = (0..200).map(|i| format!("Sentence number {i} is here.")).collect::<Vec<_>>().join(" ");
    let cut: Vec<String> = of_page(1, [(long.clone(), [0.0, 0.0, 1.0, 1.0])], Source::Pdf).into_iter().map(|chunk| chunk.text).collect();
    assert!(cut.len() > 1 && cut.iter().all(|text| text.len() <= MAX_CHARS && text.ends_with('.')), "{cut:?}");
    assert_eq!(cut.join(" "), long);
}

#[test]
fn words_lose_their_plural_and_japanese_is_cut_into_pairs() {
    assert_eq!(words("Rate Limiters, tokens and APIs"), ["rate", "limiter", "token", "and", "api"]);
    assert_eq!(words("レート 制限"), ["レー", "ート", "ト制", "制限"]);
}

// ---------- building, searching, attaching

#[tokio::test]
async fn a_search_finds_the_passage_and_its_translated_paragraph() {
    let book = Book::new("1-3");
    let index = build(&book).await;
    assert_eq!((&index.meta.skipped_pages[..], index.meta.book_rev, &index.meta.source_sha256), (&[4][..], 1, &book.sha256()));
    for (key, page, translated) in [("p2b", 2, true), ("p2a", 2, true), ("p1a", 1, true), ("p3", 3, true), ("p5", 5, false)] {
        let mut found = index.search(&text_of(key), &strings(&["extra"]), 3, 2).unwrap();
        assert_eq!((found.hits[0].chunk.page, &found.hits[0].chunk.text), (page, &text_of(key)));
        assert!(!found.below_threshold && found.top_cosine > 0.99);
        found.hits.truncate(1);
        let attached = attach_paragraphs(found.hits, &BookState::read(&book.out)).remove(0);
        let wanted = translated.then(|| (book.paragraph_id(key), format!("[VI] {key}")));
        assert_eq!((attached.translated, attached.paragraph_id.zip(attached.dst_text)), (translated, wanted), "{key}");
    }
    let vague = index.search("zebra xylophone", &[], 8, 2).unwrap();
    assert!(vague.below_threshold && vague.hits.len() == index.chunks.len(), "never empty: the flag is only advice");
    let mut pages: Vec<u32> = index.search("page", &[], 8, 1).unwrap().hits.iter().map(|hit| hit.chunk.page).collect();
    let count = pages.len();
    pages.sort_unstable();
    pages.dedup();
    assert_eq!(pages.len(), count, "one passage of each page");
    assert!(matches!(index.search("  ", &[], 8, 2), Err(BookError::Unusable(message)) if message == "câu tìm rỗng"));
}

#[tokio::test]
async fn keywords_bring_their_passage_forward() {
    let index = build(&Book::new("1-3")).await;
    let place = |keywords: &[&str]| {
        let found = index.search("which page explains it", &strings(keywords), 8, 2).unwrap();
        found.hits.iter().position(|hit| hit.chunk.page == 3).unwrap()
    };
    let (without, with) = (place(&[]), place(&["bloom", "filters", "membership"]));
    assert!(with < without && with < 2, "{without} -> {with}");
}

/// A NumPy file, as `numpy.save` writes it.
fn numpy_file(kind: &str, shape: [usize; 2], data: &[u8]) -> Vec<u8> {
    let mut header = format!("{{'descr': '{kind}', 'fortran_order': False, 'shape': ({}, {}), }}", shape[0], shape[1]);
    header += &" ".repeat(63 - (10 + header.len()) % 64);
    header.push('\n');
    [&b"\x93NUMPY\x01\x00"[..], &u16::try_from(header.len()).unwrap().to_le_bytes(), header.as_bytes(), data].concat()
}

#[tokio::test]
async fn an_index_is_read_back_and_a_strange_one_is_not() {
    let book = Book::new("1-3");
    let built = build(&book).await;
    let read = || load(&book.out, FakeEmbedder::new());
    let index = read().unwrap();
    assert_eq!((&index.chunks, &index.meta), (&built.chunks, &built.meta));
    assert!(index.vectors.values.iter().zip(&built.vectors.values).all(|(a, b)| (a - b).abs() < 1e-3));

    let folder = book.out.join(FOLDER).join(book.version().unwrap());
    let about: Value = serde_json::from_slice(&fs::read(folder.join("meta.json")).unwrap()).unwrap();
    assert_eq!((&about["ocr_pages"], &about["chunk_count"], &about["model"]), (&json!([3]), &json!(built.chunks.len()), &json!("fake-v1")));
    assert!(load(&book.out, FakeEmbedder::of_model("another-model")).is_none());
    let mut other = about.clone();
    other["format_version"] = 99.into();
    fs::write(folder.join("meta.json"), other.to_string()).unwrap();
    assert!(read().is_none(), "another format");
    fs::write(folder.join("meta.json"), about.to_string()).unwrap();
    assert!(read().is_some());

    let (vectors, shape) = (folder.join("vectors.npy"), [built.chunks.len(), built.vectors.width]);
    let halves: Vec<u8> = built.vectors.values.iter().flat_map(|value| half::f16::from_f32(*value).to_le_bytes()).collect();
    assert!(fs::read(&vectors).unwrap().ends_with(&halves), "half precision, one passage after another");
    fs::write(&vectors, numpy_file("<f2", shape, &halves)).unwrap();
    assert_eq!(read().unwrap().vectors, index.vectors, "as the Python core writes it");
    fs::write(&vectors, numpy_file("|O", [shape[0], 1], b"\x80\x04]\x94.")).unwrap();
    assert!(read().is_none(), "a pickled array is refused, not run");
    let not_a_number = [&half::f16::NAN.to_le_bytes(), &halves[2..]].concat();
    for (what, damaged) in [
        ("cut off", numpy_file("<f2", shape, &halves[..halves.len() - 2])),
        ("one passage", numpy_file("<f2", [1, shape[1]], &halves[..2 * shape[1]])),
        ("the vectors of another model", numpy_file("<f2", [shape[0], shape[1] / 2], &halves[..halves.len() / 2])),
        ("not a number", numpy_file("<f2", shape, &not_a_number)),
        ("not an array", b"x".to_vec()),
    ] {
        fs::write(&vectors, damaged).unwrap();
        assert!(read().is_none(), "{what}");
    }
    // What cannot be read is built anew, without an error.
    assert_eq!(make(store::ensure, &book, &FakeEmbedder::new()).await.chunks, built.chunks);
    assert!(read().is_some());

    fs::write(book.out.join(FOLDER).join(POINTER), r#"{"format_version": 1, "dir": "../.."}"#).unwrap();
    assert!(read().is_none());
}

#[tokio::test]
async fn a_book_that_cannot_be_indexed_says_why() {
    let book = Book::new("1-3");
    let scan = book.path("scan.pdf");
    write_pdf(&scan, &[Page { crop: WHOLE, rotate: 0, blocks: vec![] }, Page { crop: WHOLE, rotate: 0, blocks: vec![] }]);
    fs::write(book.path("broken.pdf"), "not a pdf").unwrap();
    for (name, wanted) in [("missing.pdf", "Không mở được file PDF gốc"), ("broken.pdf", "Không mở được file PDF gốc"), ("scan.pdf", "sách scan")] {
        let out = tempfile::tempdir().unwrap();
        let outcome = make_until(store::build, &book.path(name), out.path(), &FakeEmbedder::new(), &CancellationToken::new()).await;
        assert!(matches!(&outcome, Err(BookError::Unusable(message)) if message.contains(wanted)), "{name}: {:?}", outcome.err());
    }
}

#[test]
fn a_page_that_cannot_be_read_is_left_out() {
    let book = Book::new("3");
    let whole = fs::read_to_string(&book.pdf).unwrap();
    let with = |changes: &[(String, String)]| {
        let file = changes.iter().fold(whole.clone(), |file, (from, to)| {
            assert!(file.contains(from) && from.len() == to.len(), "{from}");
            file.replacen(from, to, 1)
        });
        fs::write(&book.pdf, file).unwrap();
        extract(&book.pdf, &BookState::read(&book.out))
    };
    // A page that looks for its size in its parent, which is the page itself.
    let page = |id, parent, size| format!("{id} 0 obj\n<< /Type /Page /Parent {parent} 0 R /{size} ");
    let loops = |id| (page(id, 2, "MediaBox"), page(id, id, "MediaBoy"));
    let found = with(&[loops(4), loops(8)]).unwrap();
    assert_eq!(found.skipped, [1, 4]);
    assert_eq!(found.chunks.iter().map(|chunk| chunk.page).collect::<Vec<_>>(), [2, 2, 3, 5], "page 3 has its translation");

    // A list of pages that contains itself: no page can be read.
    fs::remove_file(book.out.join("paragraphs.json")).unwrap();
    let message = with(&[("[4 0 R".into(), "[2 0 R".into())]).unwrap_err().to_string();
    assert!(message.starts_with("Không mở được file PDF gốc"), "{message}");
}

#[test]
fn the_hash_of_the_book_is_taken_from_where_it_is_known() {
    let book = Book::new("1-3");
    let (real, hash) = (book.sha256(), || source_sha256(&book.pdf, &book.out).unwrap());
    book.write("result.json", &json!({"source_sha256": "a".repeat(64)}));
    book.write("book.glossary.report.json", &json!({"fingerprint": {"pdf_sha256": "b".repeat(64)}}));
    assert_eq!(hash(), "a".repeat(64));
    book.write("result.json", &json!({"source_sha256": "no hash"}));
    assert_eq!(hash(), "b".repeat(64));
    fs::remove_file(book.out.join("book.glossary.report.json")).unwrap();
    assert_eq!(hash(), real);

    // The file is read once: it is known by its path, time and size.
    let (changed, size) = (fs::metadata(&book.pdf).unwrap().modified().unwrap(), fs::read(&book.pdf).unwrap().len());
    fs::write(&book.pdf, vec![b'x'; size]).unwrap();
    fs::File::options().write(true).open(&book.pdf).unwrap().set_modified(changed).unwrap();
    assert_eq!(hash(), real);
}

// ---------- a translation that goes on, cancelling, leftovers

#[tokio::test]
async fn scanned_pages_are_added_when_they_are_translated() {
    let (mut book, embedder) = (Book::new("1-2"), FakeEmbedder::new());
    let first = make(store::ensure, &book, &embedder).await;
    assert_eq!(first.meta.skipped_pages, [3, 4]);
    let embedded = embedder.embedded();
    assert_eq!(make(store::ensure, &book, &embedder).await.chunks, first.chunks);
    assert_eq!((embedded, embedder.embedded()), (first.chunks.len(), first.chunks.len()), "read, not embedded again");

    book.translate("1-3", 2);
    book.pdf = book.path("gone.pdf"); // not needed any more
    let second = make(store::ensure, &book, &embedder).await;
    assert_eq!(embedder.embedded() - embedded, 1, "only the page that is new");
    assert_eq!((second.meta.book_rev, &second.meta.skipped_pages[..]), (2, &[4][..]));
    assert!(second.chunks.is_sorted_by_key(|chunk| chunk.page));
    assert_eq!(second.search(&text_of("p3"), &[], 1, 2).unwrap().hits[0].chunk.page, 3);
    assert_eq!(load(&book.out, embedder).unwrap().chunks.len(), first.chunks.len() + 1);
    assert_eq!(book.versions().len(), 1);
}

/// A translation made anew from the start has the revision of the first one.
#[tokio::test]
async fn pages_of_a_new_translation_are_added_without_a_new_revision() {
    let (book, embedder) = (Book::new("1-2"), FakeEmbedder::new());
    let first = make(store::ensure, &book, &embedder).await;
    book.translate("1-4", 1);
    let mut map = read_map(&book.out).unwrap();
    map["paragraphs"].as_array_mut().unwrap().retain(|paragraph| paragraph["page"] != 4); // nothing could be read from it
    book.write("paragraphs.json", &map.into());
    let second = make(store::ensure, &book, &embedder).await;
    assert_eq!((&second.meta.skipped_pages[..], embedder.embedded()), (&[4][..], first.chunks.len() + 1));
    let version = book.version();
    make(store::ensure, &book, &embedder).await;
    assert_eq!(book.version(), version, "a page without text is not tried again and again");
}

#[tokio::test]
async fn another_edition_under_the_same_name_gets_an_index_of_its_own() {
    let book = Book::new("1-3");
    build(&book).await;
    let text = "Second edition about vector clocks that order events without a common time. ".repeat(4);
    write_pdf(&book.pdf, &[Page { crop: WHOLE, rotate: 0, blocks: vec![(60.0, 700.0, text.trim().to_owned())] }]);
    book.write("paragraphs.json", &json!({"version": 1, "paragraphs": []}));
    book.write("result.json", &json!({"status": "ok", "pages": "1", "total_pages": 1, "book_rev": 1, "source_sha256": book.sha256()}));
    let index = make(store::ensure, &book, &FakeEmbedder::new()).await;
    assert_eq!((index.chunks.len(), &index.meta.source_sha256), (1, &book.sha256()));
    assert!(index.chunks[0].text.starts_with("Second edition"));
    assert_eq!(book.versions().len(), 1);
}

#[tokio::test]
async fn a_cancelled_build_leaves_the_index_as_it_was() {
    let book = Book::new("1-3");
    build(&book).await;
    let (before, cancel) = (book.versions(), CancellationToken::new());
    let stop = cancel.clone();
    let embedder = FakeEmbedder::with(move |_| stop.cancel());
    let outcome = make_until(store::build, &book.pdf, &book.out, &embedder, &cancel).await;
    assert!(matches!(outcome, Err(BookError::Cancelled(_))));
    assert_eq!((embedder.batches(), book.versions()), (1, before), "stopped before the next batch");
    assert!(load(&book.out, FakeEmbedder::new()).is_some());
}

#[tokio::test]
async fn an_index_is_read_while_another_process_replaces_it() {
    let book = Book::new("1-3");
    build(&book).await;
    let (out, done) = (book.out.clone(), Arc::new(AtomicBool::new(false)));
    let stop = done.clone();
    let reader = std::thread::spawn(move || {
        let (mut read, mut missing) = (0, 0);
        while !stop.load(Ordering::SeqCst) {
            read += 1;
            missing += usize::from(load(&out, FakeEmbedder::new()).is_none());
        }
        (read, missing)
    });
    for _ in 0..150 {
        build(&book).await;
    }
    done.store(true, Ordering::SeqCst);
    let (read, missing) = reader.join().unwrap();
    assert!(read > 0 && missing == 0, "{missing} of {read}");
}

#[tokio::test]
async fn what_a_killed_process_left_is_cleaned_up() {
    let book = Book::new("1-3");
    build(&book).await;
    let (old, dead) = (book.version(), book.out.join(FOLDER).join(".tmp-deadbeef"));
    fs::create_dir(&dead).unwrap();
    fs::write(dead.join("vectors.npy"), "half written").unwrap();
    book.translate("1-3", 2);
    make(store::ensure, &book, &FakeEmbedder::new()).await;
    assert_ne!(book.version(), old);
    assert_eq!(book.versions(), [book.version().unwrap()]);
}

// ---------- the indexes of a process

/// Holds the embedder in its first batch until it is let go.
struct Gate {
    inside: Receiver<()>,
    release: Sender<()>,
}

fn gate() -> (Gate, Arc<FakeEmbedder>) {
    let (entered, inside) = channel();
    let (release, released) = channel();
    let held = Mutex::new((entered, released));
    let embedder = FakeEmbedder::with(move |batch| {
        if batch == 1 {
            let held = held.lock().unwrap();
            held.0.send(()).unwrap();
            let _ = held.1.recv_timeout(SOON);
        }
    });
    (Gate { inside, release }, embedder)
}

impl Gate {
    async fn entered(self) -> Sender<()> {
        spawn_blocking(move || self.inside.recv_timeout(SOON).unwrap()).await.unwrap();
        self.release
    }
}

/// The indexes with `embedder`, and how often it was asked for.
fn indexes(embedder: &Arc<FakeEmbedder>) -> (BookIndexes, Arc<AtomicUsize>) {
    let (embedder, loads) = (embedder.clone(), Arc::<AtomicUsize>::default());
    let count = loads.clone();
    let indexes = BookIndexes::with_loader(Box::new(move |_, _| {
        count.fetch_add(1, Ordering::SeqCst);
        let embedder = embedder.clone();
        Box::pin(async move { Ok(embedder as Arc<dyn Embedder>) })
    }));
    (indexes, loads)
}

type Question = JoinHandle<Result<Arc<BookIndex>, BookError>>;

/// A question that waits for an index, and every progress it hears of.
fn ask(indexes: &BookIndexes, pdf: &Path, out: &Path) -> (Question, Arc<Mutex<Vec<Progress>>>) {
    let (indexes, pdf, out): (_, PathBuf, PathBuf) = (indexes.clone(), pdf.to_owned(), out.to_owned());
    let (sender, mut steps) = watch::channel(Progress::START);
    let seen = Arc::<Mutex<Vec<Progress>>>::default();
    let heard = seen.clone();
    tokio::spawn(async move {
        while steps.changed().await.is_ok() {
            heard.lock().unwrap().push(*steps.borrow_and_update());
        }
    });
    (tokio::spawn(async move { indexes.get(&pdf, &out, &sender).await }), seen)
}

async fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let wait = async {
        while !holds() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, wait).await.unwrap_or_else(|_| panic!("not reached: {what}"));
}

#[tokio::test]
async fn questions_about_one_book_share_a_build() {
    let (book, (gate, embedder)) = (Book::new("1-3"), gate());
    let (indexes, loads) = indexes(&embedder);
    let ((first, seen), (second, _)) = (ask(&indexes, &book.pdf, &book.out), ask(&indexes, &book.pdf, &book.out));
    gate.entered().await.send(()).unwrap();
    let (first, second) = (first.await.unwrap().unwrap(), second.await.unwrap().unwrap());
    assert!(Arc::ptr_eq(&first, &second) && loads.load(Ordering::SeqCst) == 1);
    let total = first.chunks.len() as u64;
    until("the last progress", || seen.lock().unwrap().contains(&Progress { stage: Stage::Index, done: total, total })).await;
    let batches = embedder.batches();
    let again = ask(&indexes, &book.pdf, &book.out).0.await.unwrap().unwrap();
    assert!(Arc::ptr_eq(&again, &first) && embedder.batches() == batches, "kept in memory");

    book.translate("1-4", 2);
    let changed = ask(&indexes, &book.pdf, &book.out).0.await.unwrap().unwrap();
    assert_eq!((changed.meta.book_rev, changed.meta.skipped_pages.len()), (2, 0), "a translation that went on is seen");
    assert_eq!(loads.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_build_stops_when_nobody_waits_and_the_next_question_waits_for_that() {
    let (book, (gate, embedder)) = (Book::new("1-3"), gate());
    let (indexes, _) = indexes(&embedder);
    let ((one, beats), (two, _)) = (ask(&indexes, &book.pdf, &book.out), ask(&indexes, &book.pdf, &book.out));
    let release = gate.entered().await;
    until("progress is repeated while a batch takes long", || beats.lock().unwrap().len() >= 3).await;
    assert_eq!(beats.lock().unwrap()[0], Progress::START);
    one.abort();
    assert!(one.await.is_err_and(|e| e.is_cancelled()));
    let (three, _) = ask(&indexes, &book.pdf, &book.out); // joins the build, which `two` still waits for
    tokio::time::sleep(Duration::from_millis(50)).await;
    for question in [two, three] {
        question.abort();
        let _ = question.await;
    }
    assert!(indexes.is_building(), "the batch goes on");
    let (next, _) = ask(&indexes, &book.pdf, &book.out);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!next.is_finished() && embedder.batches() == 1);
    release.send(()).unwrap();
    let index = next.await.unwrap().unwrap();
    assert_eq!(embedder.batches(), 1 + index.chunks.len().div_ceil(store::BATCH), "the first build stopped after its batch");
    assert_eq!(book.versions(), [book.version().unwrap()]);
}

/// A full disk, or a folder that is read-only.
#[tokio::test]
async fn an_index_that_cannot_be_saved_is_used_from_memory() {
    let (book, embedder) = (Book::new("1-2"), FakeEmbedder::new());
    fs::write(book.out.join(FOLDER), "no folder can be made here").unwrap();
    let (indexes, _) = indexes(&embedder);
    let first = ask(&indexes, &book.pdf, &book.out).0.await.unwrap().unwrap();
    assert_eq!(first.search(&text_of("p5"), &[], 1, 2).unwrap().hits[0].chunk.page, 5);
    let again = ask(&indexes, &book.pdf, &book.out).0.await.unwrap().unwrap();
    assert!(Arc::ptr_eq(&first, &again) && embedder.embedded() == first.chunks.len(), "the next question builds nothing");

    let cancel = CancellationToken::new();
    let (stop, batches) = (cancel.clone(), first.chunks.len().div_ceil(store::BATCH));
    let last = FakeEmbedder::with(move |batch| if batch == batches { stop.cancel() });
    let outcome = make_until(store::build, &book.pdf, &book.out, &last, &cancel).await;
    assert!(matches!(outcome, Err(BookError::Cancelled(_))), "a cancel stays a cancel");
}

#[tokio::test]
async fn a_question_that_gives_up_stops_the_build() {
    let (book, (gate, embedder)) = (Book::new("1-3"), gate());
    let (indexes, _) = indexes(&embedder);
    let (progress, _steps) = watch::channel(Progress::START);
    assert!(timeout(Duration::from_millis(300), indexes.get(&book.pdf, &book.out, &progress)).await.is_err());
    gate.release.send(()).unwrap();
    until("the build has stopped", || !indexes.is_building()).await;
    assert_eq!((embedder.batches(), book.version()), (1, None));
}

#[tokio::test]
async fn stopping_waits_for_the_builds() {
    let (book, (gate, embedder)) = (Book::new("1-3"), gate());
    let (indexes, _) = indexes(&embedder);
    let (question, _) = ask(&indexes, &book.pdf, &book.out);
    let release = gate.entered().await;
    let stopping = tokio::spawn({
        let indexes = indexes.clone();
        async move { indexes.stop().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!stopping.is_finished());
    release.send(()).unwrap();
    stopping.await.unwrap();
    assert!(!indexes.is_building() && matches!(question.await.unwrap(), Err(BookError::Cancelled(_))));
    assert_eq!((embedder.batches(), book.version()), (1, None));
}

#[tokio::test]
async fn a_build_that_fails_tells_the_question_and_leaves_nothing() {
    let book = Book::new("1-3");
    let (indexes, _) = indexes(&FakeEmbedder::new());
    let outcome = ask(&indexes, &book.path("missing.pdf"), &book.out).0.await.unwrap();
    assert!(matches!(outcome, Err(BookError::Unusable(message)) if message.starts_with("Không mở được file PDF gốc")));
    assert!(!indexes.is_building());
}

#[tokio::test]
async fn a_build_that_panics_tells_every_question_and_leaves_nothing() {
    let book = Book::new("1-3");
    let loader = BookIndexes::with_loader(Box::new(|_, _| panic!("a loader that fails")));
    let embedder = FakeEmbedder::with(|_| panic!("an embedder that fails"));
    for indexes in [loader, indexes(&embedder).0] {
        let questions = [(); 2].map(|()| ask(&indexes, &book.pdf, &book.out).0);
        for question in questions {
            let outcome = tokio::time::timeout(Duration::from_secs(20), question).await.expect("an end").unwrap();
            assert!(matches!(outcome, Err(BookError::Internal(_))));
        }
        assert!(!indexes.is_building());
    }
}
