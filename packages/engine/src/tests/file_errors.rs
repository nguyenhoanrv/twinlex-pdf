use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};

use mupdf::Size;
use mupdf::pdf::{Encryption, PdfWriteOptions};

use crate::downloads::{DownloadError, EnsureError};
use crate::file_errors::{check_input, code_of};
use crate::llm::LlmError;
use crate::pdf_store;

/// Each in a file of its own: on Windows a file that another program still looks at, such as a virus scanner, cannot be replaced.
fn pdf(folder: &Path, producer: Option<&str>, user_password: Option<&str>) -> PathBuf {
    let mut document = pdf_store::new();
    document.new_page(Size::new(200.0, 200.0)).unwrap();
    if let Some(producer) = producer {
        let mut info = document.new_dict().unwrap();
        info.dict_put("Producer", mupdf::pdf::PdfObject::new_string(producer).unwrap()).unwrap();
        document.trailer().unwrap().dict_put("Info", info).unwrap();
    }
    let mut options = PdfWriteOptions::default();
    if let Some(password) = user_password {
        options.set_encryption(Encryption::Aes256).set_owner_password("owner").set_user_password(password);
    }
    let path = tempfile::Builder::new().suffix(".pdf").tempfile_in(folder).unwrap().path().to_owned();
    document.save_with_options(path.to_str().unwrap(), options).unwrap();
    path
}

#[test]
fn a_pdf_that_cannot_be_translated_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let code = |path: PathBuf| check_input(&path).map_err(|e| e.code);
    assert_eq!(code(pdf(folder.path(), None, Some("secret"))), Err("pdf_password"));
    let mark = "BabelDOCv0.7.1_1798450662.0_Translation_generated_by_AI,please_carefully_discern";
    assert_eq!(code(pdf(folder.path(), Some(mark), None)), Err("pdf_translated"));
    assert_eq!(code(pdf(folder.path(), Some("Word"), None)), Ok(()));
    assert_eq!(code(pdf(folder.path(), None, None)), Ok(()));
    assert_eq!(code(pdf(folder.path(), None, Some(""))), Ok(()), "restrictions, but no password to open it");
    for broken in ["%PDF-1.7\nnot a pdf", "<html></html>", ""] {
        let path = folder.path().join("broken.pdf");
        std::fs::write(&path, broken).unwrap();
        assert_eq!(code(path), Err("pdf_broken"), "{broken:?}");
    }
}

#[derive(Debug, thiserror::Error)]
#[error("không ghi được")]
struct Wrapped(#[source] io::Error);

#[test]
fn codes_of_errors() {
    let code = |error: Box<dyn Error>| code_of(&*error);
    assert_eq!(code(Box::new(io::Error::from(io::ErrorKind::StorageFull))).as_deref(), Some("disk_full"));
    assert_eq!(code(Box::new(Wrapped(io::ErrorKind::StorageFull.into()))).as_deref(), Some("disk_full"));
    assert_eq!(code("write: No space left on device".into()).as_deref(), Some("disk_full"), "a library without an error number");
    assert_eq!(code(Box::new(Wrapped(io::ErrorKind::PermissionDenied.into()))).as_deref(), Some("file_access"));
    #[cfg(windows)]
    assert_eq!(code(Box::new(io::Error::from_raw_os_error(32))).as_deref(), Some("file_access"), "held by another program");
    let of_model = LlmError { message: "x (billing)".into(), code: Some("billing".into()), retry_after: None };
    assert_eq!(code(Box::new(of_model)).as_deref(), Some("billing"));
    assert_eq!(code(Box::new(EnsureError::Download(DownloadError("x".into())))).as_deref(), Some("asset_download"));
    let full = EnsureError::Disk(io::ErrorKind::StorageFull.into());
    assert_eq!(code(Box::new(full)).as_deref(), Some("disk_full"));
    assert_eq!(code("khác".into()), None);
}
