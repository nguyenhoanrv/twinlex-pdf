//! The command that only makes the table of terms.

use std::process::Output;

use serde_json::{Value, json};

use crate::command::{MODEL, NO_FILE, twinlex};
use crate::documents::{ALL_TERMS, Folder, LATE_TERM, TERMS};
use crate::stub::{Provider, Stub, extracts, summarises};

/// Runs it for the document of `folder`; the table is `terms.csv` in a folder that is not there yet.
fn glossary(folder: &Folder, provider: &Provider, more: &[&str]) -> Output {
    let mut command = twinlex();
    command.arg("glossary").arg(&folder.pdf).arg("--out").arg(folder.beside("new/terms.csv"));
    command.args(["--model", MODEL, "--api-base", &provider.url(), "--env-file", NO_FILE]).env("OPENAI_API_KEY", "stub");
    command.args(more).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn table_of(folder: &Folder) -> (String, Value) {
    let read = |name: &str| std::fs::read_to_string(folder.beside(name)).unwrap();
    (read("new/terms.csv"), serde_json::from_str(&read("new/terms.report.json")).unwrap())
}

#[test]
fn the_terms_of_some_pages_are_written_without_a_translation() {
    let (folder, provider) = (Folder::paper(), Stub { terms: &ALL_TERMS, ..Stub::default() }.start());
    let core = folder.write("core.csv", "source,target\nabstain,bỏ phiếu trắng\n");
    let ended = glossary(&folder, &provider, &["--pages", "1-2", "--core", core.to_str().unwrap(), "--workers", "2"]);
    let (said, log) = (text(&ended.stdout), text(&ended.stderr));
    assert_eq!((ended.status.code(), log.as_str()), (Some(0), "lõi Rust chạy lệnh glossary\n"));
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines[0], "== Ngôn ngữ nguồn: tiếng Anh (tự nhận)");
    assert!(lines.iter().any(|line| line.starts_with("paper.pdf: 10 trang (2 trang dùng để rút)") && line.ends_with("bảng ngành 1 mục")), "{said}");
    assert!(lines.last().unwrap().starts_with("ghi ") && said.contains("\nsoát: "), "{said}");

    let (table, report) = table_of(&folder);
    assert!(table.starts_with("source,target,tgt_lng\r\nabstain,bỏ phiếu trắng,vi\r\n"), "{table}");
    assert!(TERMS.iter().all(|term| table.contains(term)) && !table.contains(LATE_TERM), "only the terms of the pages asked for: {table}");
    assert_eq!((&report["fingerprint"]["pages"], &report["fingerprint"]["review"]), (&json!("1-2"), &json!(true)));
    assert_eq!((&report["model"], &report["failed_calls"]), (&json!(MODEL), &json!(0)));
    assert!(!folder.out.exists(), "nothing is translated");
}

#[test]
fn the_review_of_the_terms_can_be_switched_off() {
    let (folder, provider) = (Folder::paper(), Stub { terms: &TERMS, ..Stub::default() }.start());
    let ended = glossary(&folder, &provider, &["--pages", "1", "--no-review", "--source-lang", "en"]);
    assert!(ended.status.success(), "{}", text(&ended.stderr));
    assert!(text(&ended.stdout).starts_with("== Ngôn ngữ nguồn: tiếng Anh (chọn tay)\n"));
    assert!(provider.requests().iter().all(|request| extracts(request) || summarises(request)), "no request for a review");
    let (_, report) = table_of(&folder);
    assert_eq!((&report["fingerprint"]["review"], &report["review_changes"]), (&json!(false), &json!([])));
}

#[test]
fn what_is_wrong_is_said_before_the_model_is_asked() {
    let (folder, provider) = (Folder::paper(), Stub::default().start());
    for (more, why) in [(["--pages", "1,x"], "số trang không hợp lệ"), (["--core", "/khong-co.csv"], "không đọc được bảng ngành /khong-co.csv")] {
        let ended = glossary(&folder, &provider, &more);
        let log = text(&ended.stderr);
        let last = log.lines().last().unwrap();
        assert!(ended.status.code() == Some(1) && last.starts_with("lỗi: ") && last.contains(why), "{log}");
    }
    assert_eq!(provider.count(), 0);
}

/// The user is told that the key is refused, and no table is left that looks complete.
#[test]
fn a_refused_key_ends_the_command() {
    let (folder, provider) = (Folder::paper(), Stub { fails_after: Some((0, 401)), ..Stub::default() }.start());
    let ended = glossary(&folder, &provider, &["--pages", "1"]);
    let log = text(&ended.stderr);
    assert!(ended.status.code() == Some(1) && log.lines().last().unwrap().starts_with("lỗi: "), "{log}");
    assert!(!folder.beside("new/terms.csv").exists());
}
