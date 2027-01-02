//! Files that a child process must not hold on Windows.

use std::process::{Command, Stdio};

use crate::tests::support::TEXT_PDF;
use crate::{inherited_files, pdf_store};

#[test]
fn a_child_process_does_not_hold_the_pdfs_that_were_open_when_it_started() {
    for (kept, number) in [(false, 1), (true, 2)] {
        let folder = tempfile::tempdir().unwrap();
        let (pdf, new) = (folder.path().join("a.pdf"), folder.path().join("new.pdf"));
        std::fs::copy(TEXT_PDF, &pdf).unwrap();
        std::fs::write(&new, "new").unwrap();
        let document = pdf_store::open(pdf.to_str().unwrap()).unwrap();
        if kept {
            inherited_files::keep();
        }
        // waits for its stdin to end
        let mut child = Command::new("findstr").arg("x").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        drop(document);
        // without the call the child still has the file; other tests may make it for this one at any time, so that only tells when it is so
        let replaced = std::fs::rename(&new, &pdf);
        println!("run {number}: {replaced:?}");
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(!kept || replaced.is_ok(), "{replaced:?}");
    }
}
