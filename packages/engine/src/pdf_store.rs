//! A store of MuPDF's own for every thread that opens PDFs.
//!
//! MuPDF keeps fonts, colour spaces and pictures it has read in one store for the whole process. Where such an object stands in the page
//! itself and not behind a number of its own, a look into the store compares it with those of every other open document, and looks up objects
//! of that document while another thread changes or closes it: the process crashes. Equal references (`5 0 R`) of two documents also count as
//! the same object, so a page may get the font of another book. Documents never leave their thread, so a store for each thread keeps the
//! documents of different threads apart.
//!
//! Open documents with these functions only; `clippy.toml` refuses those of the crate.

use std::cell::Cell;
use std::ffi::c_void;

use mupdf::pdf::PdfDocument;
use twinlex_contracts::own_files::no_child_starts;

/// Bytes a store may hold, as in the one MuPDF makes (`FZ_STORE_DEFAULT`).
const SIZE: usize = 256 << 20;

unsafe extern "C" {
    fn fz_drop_store_context(context: *mut c_void);
    fn fz_new_store_context(context: *mut c_void, size: usize);
}

/// Gives this thread its own store, once. Call it on a thread whose documents are opened by other code, before that code runs.
pub fn use_own() {
    thread_local! { static HAS_OWN: Cell<bool> = const { Cell::new(false) } }
    if HAS_OWN.replace(true) {
        return;
    }
    const { assert!(size_of::<mupdf::Context>() == size_of::<*mut c_void>()) };
    // SAFETY: the crate's `Context` holds nothing but the pointer to this thread's context (same size, checked above; the crate's version is
    // fixed), which lives until the thread ends. Dropping gives back the context's share of the store of the process, which the crate's base
    // context keeps alive, and the new one is put in its place; the context drops it when the thread ends. This thread has no document open.
    unsafe {
        let context: *mut c_void = std::mem::transmute(mupdf::Context::get());
        fz_drop_store_context(context);
        fz_new_store_context(context, SIZE);
    }
}

#[expect(clippy::disallowed_methods, reason = "the thread has its own store")]
pub fn open(path: &str) -> Result<PdfDocument, mupdf::Error> {
    use_own();
    let _for_this_process_only = no_child_starts();
    PdfDocument::open(path)
}

#[expect(clippy::disallowed_methods, reason = "the thread has its own store")]
pub fn from_bytes(bytes: &[u8]) -> Result<PdfDocument, mupdf::Error> {
    use_own();
    PdfDocument::from_bytes(bytes)
}

#[expect(clippy::disallowed_methods, reason = "the thread has its own store")]
pub fn new() -> PdfDocument {
    use_own();
    PdfDocument::new()
}
