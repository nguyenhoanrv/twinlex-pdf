//! What `translate` says when it cannot start.

use std::process::Command;

use serde_json::Value;

/// What goes wrong before the first step is told like everything else, and leaves nothing behind.
#[test]
fn a_translation_that_cannot_start_says_why() {
    let folder = tempfile::tempdir().unwrap();
    let pdf = folder.path().join("hỏng.pdf");
    std::fs::write(&pdf, "not a PDF").unwrap();
    let start = |more: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_twinlex"));
        command.arg("translate").arg(&pdf).args(more);
        command.output().unwrap()
    };
    let output = start(&["--progress-json"]);
    let (stdout, stderr) = (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap());
    let event: Value = serde_json::from_str(&stdout).expect("one event");
    assert_eq!((output.status.code(), &event["type"], &event["cancelled"]), (Some(1), &"error".into(), &false.into()));
    assert!(event["code"].is_string() && event["log_path"].is_null(), "{event}");
    assert_eq!(stderr.lines().last().unwrap(), format!("lỗi: {}", event["message"].as_str().unwrap()));
    assert_eq!(start(&[]).status.code(), Some(1));
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1, "no output folder");
}
