//! Errors about files, given a code so that the app can say what happened: an input PDF that cannot be translated, a full disk, a file that
//! cannot be read or written.
//!
//! The codes go where the codes of failed model calls go (`error` progress event, `error_code` of result.json). Unlike those, they say
//! nothing about the model, so a run that ends with one is not recorded as stopped by the provider.

use std::error::Error;
use std::io;
use std::path::Path;

use mupdf::MetadataName;
use mupdf::pdf::PdfDocument;

use crate::downloads::{DownloadError, EnsureError};
use crate::llm::LlmError;
use crate::pdf_store;

/// Ends the `producer` of every translated PDF.
pub const AI_MARK: &str = "Translation_generated_by_AI,please_carefully_discern";
/// From libraries that keep no error number.
const NO_SPACE_TEXTS: [&str; 2] = ["No space left on device", "not enough space on the disk"];
/// ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION of Windows: another program holds the file.
const WINDOWS_IN_USE: [i32; 2] = [32, 33];

/// Whether another program may be the reason: Windows refuses to replace or delete a file that is open, with one of two errors.
pub fn is_held(error: &io::Error) -> bool {
    let is_in_use = error.raw_os_error().is_some_and(|code| WINDOWS_IN_USE.contains(&code));
    cfg!(windows) && (is_in_use || error.kind() == io::ErrorKind::PermissionDenied)
}

/// The input PDF cannot be translated as it is. `code`: pdf_password, pdf_broken or pdf_translated.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct InputError {
    pub message: String,
    pub code: &'static str,
}

/// Refuses, before anything is paid for, a PDF that needs a password, cannot be read, or is itself a translation.
pub fn check_input(pdf: &Path) -> Result<(), InputError> {
    let name = pdf.file_name().unwrap_or(pdf.as_os_str()).to_string_lossy();
    let refuse = |message: String, code| Err(InputError { message, code });
    let broken = |e: mupdf::Error| InputError { message: format!("{name} bị hỏng hoặc không phải file PDF: {e}"), code: "pdf_broken" };
    let document = open_pdf(pdf).map_err(broken)?;
    if document.needs_password().map_err(broken)? {
        return refuse(format!("{name} có mật khẩu nên không mở được: hãy gỡ mật khẩu rồi dịch lại"), "pdf_password");
    }
    if document.page_count().map_err(broken)? == 0 {
        return refuse(format!("{name} không có trang nào: file bị hỏng"), "pdf_broken");
    }
    if document.metadata(MetadataName::Producer).is_ok_and(|producer| producer.contains(AI_MARK)) {
        return refuse(format!("{name} đã là một bản dịch: hãy dịch từ file gốc"), "pdf_translated");
    }
    Ok(())
}

/// Opens a PDF; MuPDF takes paths as text.
pub fn open_pdf(pdf: &Path) -> Result<PdfDocument, mupdf::Error> {
    pdf_store::open(pdf.to_string_lossy().as_ref())
}

/// `disk_full` or `file_access` when the error, or what caused it, is about a file.
fn file_code_of(error: &(dyn Error + 'static)) -> Option<&'static str> {
    let mut next = Some(error);
    while let Some(error) = next {
        if let Some(error) = error.downcast_ref::<io::Error>() {
            match error.kind() {
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => return Some("disk_full"),
                io::ErrorKind::PermissionDenied => return Some("file_access"),
                _ if is_held(error) => return Some("file_access"),
                _ => {}
            }
        }
        let text = error.to_string();
        if NO_SPACE_TEXTS.iter().any(|full| text.contains(full)) {
            return Some("disk_full");
        }
        next = error.source();
    }
    None
}

/// The code of a failed run: of the model calls, of the input PDF, of a download the run needs, or of a file problem.
pub fn code_of(error: &(dyn Error + 'static)) -> Option<String> {
    if let Some(error) = error.downcast_ref::<LlmError>() {
        return error.code.clone();
    }
    if let Some(error) = error.downcast_ref::<InputError>() {
        return Some(error.code.to_owned());
    }
    match error.downcast_ref::<EnsureError>() {
        Some(EnsureError::Download(_)) => return Some(DownloadError::CODE.to_owned()),
        Some(EnsureError::Disk(error)) => return file_code_of(error).map(str::to_owned),
        _ => {}
    }
    file_code_of(error).map(str::to_owned)
}
