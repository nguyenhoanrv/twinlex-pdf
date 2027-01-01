//! A Japanese document from its text layer to the translation.

use serde_json::json;

use crate::command::Translate;
use crate::documents::Folder;
use crate::golden::Golden;
use crate::stub::Stub;

/// The language is found without asking, and stays with the translation.
#[test]
fn the_language_is_found_and_kept() {
    let (folder, provider) = (Folder::fixture("ja"), Stub::default().start());
    let ended = Translate::with(&folder, &provider).succeed();
    assert!(ended.stderr.contains("Ngôn ngữ nguồn: tiếng Nhật (tự nhận)"), "{}", ended.stderr);
    let results = folder.results();
    for (place, value) in
        [("event", &ended.last()["result"]), ("result", &results.result()), ("memory", &results.json("translations.json")), ("runs", results.runs().last().unwrap())]
    {
        assert_eq!(value["source_lang"], json!("ja"), "{place}");
    }
    let text = results.text();
    assert!(text.contains("[VI]") && text.contains("経路選択器"), "the stand-in leaves the Japanese in, and the fonts draw it: {text}");

    let paid = provider.count();
    Translate::with(&folder, &provider).args(&["--rebuild"]).succeed();
    assert_eq!((&results.result()["source_lang"], provider.count()), (&json!("ja"), paid));
    let refused = Translate::with(&folder, &provider).args(&["--rebuild", "--source-lang", "en"]).run();
    refused.assert_failed("tiếng Nhật");
    assert_eq!(provider.count(), paid);
}

/// `--ocr-lang` is the older name of the choice. Two that differ are refused before anything is asked.
#[test]
fn the_older_name_of_the_language_still_counts() {
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    let run = |args: &[&str]| Translate::with(&folder, &provider).args(&["--pages", "1"]).args(args);
    run(&["--ocr-lang", "jpn", "--source-lang", "en"]).run().assert_failed("khác --source-lang en");
    assert_eq!((provider.count(), folder.out.exists()), (0, false));
    run(&["--ocr-lang", "jpn"]).succeed();
    assert_eq!(folder.results().result()["source_lang"], "ja");
}

#[test]
fn golden_japanese() {
    Golden::new("ja").translate_and_rebuild(("経路選択器", "bộ chọn đường"));
}
