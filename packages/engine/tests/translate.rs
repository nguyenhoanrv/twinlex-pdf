//! Which engine translates a document, and what the command says when it cannot start.
//!
//! Whole translations are tested by the Python core's tests, which run this command when TWINLEX_TEST_ENGINE is `rust`.

use std::ffi::OsString;
use std::process::Command;

use serde_json::Value;
use twinlex_engine::env::Env;
use twinlex_engine::{CHOICE, Engine, engine_for};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/golden/fixtures");

/// The engine for the fixture, with more arguments.
fn engine(choice: Option<&str>, fixture: &str, more: &[&str]) -> Engine {
    let mut variables = Env::default();
    if let Some(choice) = choice {
        variables.set(CHOICE, choice);
    }
    let pdf = format!("{FIXTURES}/{fixture}.pdf");
    let args: Vec<OsString> = ["translate", &pdf].iter().chain(more).map(Into::into).collect();
    engine_for(&args, &variables)
}

/// A translation stays with the Python core until the variable asks for this engine, and then for what this engine cannot do yet.
#[test]
fn a_translation_goes_to_the_engine_that_can_do_it() {
    let rust = Some("rust");
    assert_eq!((engine(None, "text", &[]), engine(Some("python"), "text", &[])), (Engine::Python, Engine::Python));
    let arguments = ["--out", "x", "--pages", "1", "--progress-json", "--port", "9", "--no-review", "--qps", "4", "--ocr", "skip"];
    assert_eq!((engine(rust, "text", &[]), engine(rust, "text", &arguments)), (Engine::Rust, Engine::Rust));
    let of_python: [&[&str]; 9] = [
        &["--rebuild"],
        &["--append"],
        &["--ocr", "force"],
        &["--image-mode", "overlay"],
        &["--source-lang", "ja"],
        &["--ocr-lang", "eng"],
        &["--", "--x"],
        &["--help"],
        &["--khong-co"],
    ];
    for more in of_python {
        assert_eq!(engine(rust, "text", more), Engine::Python, "{more:?}");
    }
    assert_eq!(["scan", "slides", "ja"].map(|fixture| engine(rust, fixture, &[])), [Engine::Python; 3], "scans, pictures, Japanese");
    assert_eq!(engine(rust, "khong-co", &[]), Engine::Rust, "a file nobody can translate needs no other engine");
}

/// What goes wrong before the first step is told like everything else, and leaves nothing behind.
#[test]
fn a_translation_that_cannot_start_says_why() {
    let folder = tempfile::tempdir().unwrap();
    let pdf = folder.path().join("hỏng.pdf");
    std::fs::write(&pdf, "not a PDF").unwrap();
    let start = |more: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_twinlex"));
        command.arg("translate").arg(&pdf).args(more).env(CHOICE, "rust");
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
