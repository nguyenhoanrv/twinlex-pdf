//! Files that a child process must not hold on Windows.

use std::process::{Command, Stdio};

use twinlex_contracts::own_files::start_child;

use crate::files::rename_over;
use crate::tests::support::TEXT_PDF;
use crate::{file_holders, pdf_store};

#[test]
fn a_child_process_does_not_hold_the_pdfs_that_were_open_when_it_started() {
    for (kept, number) in [(false, 1), (true, 2)] {
        let folder = tempfile::tempdir().unwrap();
        let (pdf, new) = (folder.path().join("a.pdf"), folder.path().join("new.pdf"));
        std::fs::copy(TEXT_PDF, &pdf).unwrap();
        std::fs::write(&new, "new").unwrap();
        let document = pdf_store::open(pdf.to_str().unwrap()).unwrap();
        // waits for its stdin to end
        let mut command = Command::new("findstr");
        command.arg("x").stdin(Stdio::piped()).stdout(Stdio::null());
        let mut child = if kept { start_child(|| command.spawn()) } else { command.spawn() }.unwrap();
        drop(document);
        // without the call the child still has the file; other tests may make it for this one at any time, so that only tells when it is so
        let replaced = std::fs::rename(&new, &pdf);
        println!("run {number}: {replaced:?}, held by {:?}", file_holders::names(&pdf));
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(!kept || replaced.is_ok(), "{replaced:?}");
    }
}

#[test]
fn the_error_names_the_program_that_has_the_file_open() {
    let folder = tempfile::tempdir().unwrap();
    let (pdf, new) = (folder.path().join("a.pdf"), folder.path().join("new.pdf"));
    std::fs::copy(TEXT_PDF, &pdf).unwrap();
    std::fs::write(&new, "new").unwrap();
    let document = pdf_store::open(pdf.to_str().unwrap()).unwrap();
    let [name] = &file_holders::names(&pdf)[..] else { panic!("only this process has it open") };
    assert!(name.contains("twinlex_engine"), "{name}");
    let error = rename_over(&new, &pdf).unwrap_err();
    assert!(error.to_string().starts_with(&format!("a.pdf đang được {name} mở nên không thay được")), "{error}");
    drop(document);
    assert!(file_holders::names(&pdf).is_empty());
    rename_over(&new, &pdf).unwrap();
}
