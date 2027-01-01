//! What the arguments of a translation change.

use serde_json::{Value, json};

use crate::command::Translate;
use crate::documents::{Folder, pages_of};
use crate::stub::Stub;

/// The user can switch a step off. The contents page is translated by BabelDOC then, like every other page.
#[test]
fn a_step_that_is_switched_off_is_left_out() {
    let (folder, provider) = (Folder::fixture("toc"), Stub::default().start());
    Translate::with(&folder, &provider).args(&["--no-toc", "--no-retouch"]).succeed();
    let result = folder.results().result();
    assert!(result["toc"].is_null() && result["retouch"].is_null(), "{result}");
    assert!(provider.requests().iter().all(|request| !request.contains("toc entry")));
    assert!(pages_of(&folder.results().translated())[0].contains("[VI]"));
}

/// A page whose titles have no translation must not look finished.
#[test]
#[ignore = "the engine does not look for titles without a translation after the contents pages, and the run ends as if it were complete"]
fn a_contents_page_without_an_answer_fails_the_run() {
    let (folder, provider) = (Folder::fixture("toc"), Stub { fails_at: Some("toc entry"), ..Stub::default() }.start());
    let ended = Translate::with(&folder, &provider).run();
    ended.assert_failed("đoạn chưa dịch được");
    assert!(provider.requests().iter().any(|request| request.contains("toc entry")));
    assert_eq!(folder.results().result()["status"], "failed");
}

/// Which provider answers is a question for `OpenRouter` only, and another server may not understand it.
#[test]
fn a_self_chosen_server_gets_no_choice_of_provider() {
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    let run = Translate::at(&folder.pdf, &folder.out, &provider.url(), "openrouter/deepseek/deepseek-chat");
    run.args(&["--pages", "1"]).variables(&[("OPENROUTER_API_KEY", "stub")]).succeed();
    let bodies = provider.bodies();
    assert!(!bodies.is_empty() && bodies.iter().all(|body| body.get("provider").is_none() && body["model"] != Value::Null), "{bodies:?}");
}

#[test]
fn a_book_keeps_its_language() {
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    Translate::with(&folder, &provider).args(&["--pages", "1"]).succeed();
    let sent = provider.count();
    let ended = Translate::with(&folder, &provider).args(&["--append", "--pages", "2", "--source-lang", "ja"]).run();
    ended.assert_failed("tiếng Anh");
    assert_eq!((provider.count(), &folder.results().result()["source_lang"]), (sent, &json!("en")));
}
