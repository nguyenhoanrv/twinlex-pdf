//! Whole runs of the command `twinlex`, as the app starts it, with a stand-in for the model provider: nothing is paid for.
//!
//! Needs the model gateway (`npm run build --workspace @twinlex/gateway`). The layout model is downloaded when it is not there yet.

mod append;
/// The stand-in for the embedding model.
#[allow(dead_code, reason = "the books of the unit tests are not needed here")]
#[path = "../../src/tests/books.rs"]
mod books;
mod command;
mod contracts;
mod documents;
mod errors;
mod figures;
mod first_run;
mod golden;
mod japanese;
mod index;
mod maps;
mod missing_downloads;
mod options;
mod packaged;
mod pictures;
mod progress;
mod read_documents;
mod reading;
mod rebuild;
mod records;
mod references;
mod retranslate;
mod scans;
mod secrets;
/// The HTTP server of the unit tests. It names these modules of the crate.
#[allow(dead_code, reason = "not every helper of the unit tests is needed here")]
#[path = "../../src/tests/support.rs"]
mod server;
mod slides;
mod stop_and_continue;
mod stub;
mod terms;
mod translated_again;

use twinlex_engine::{book, drawing, embed_model, env, json, out_dir, pages, paragraphs, pdf_store};
