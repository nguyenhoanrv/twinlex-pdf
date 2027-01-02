use std::collections::{BTreeSet, HashSet};

use serde_json::{Value, json};

use super::support::contracts;
use crate::edits::*;
use crate::glossary::table::{Terms, norm, read_rows, write_rows};
use crate::memory::{Memory, source_key};
use crate::review::guards::override_problem;
use crate::text::strip;

#[test]
fn edits_are_checked_one_by_one() {
    let folder = tempfile::tempdir().unwrap();
    let source = "Value {v1} is 3";
    let edit = |translation: &str| json!({"source_key": source_key(source), "src_text": "x", "translation": translation});
    let items = json!({"p1-01": edit(" Giá trị {v1} là 3 "), "p1-02": {"source_key": 1}, "p1-03": {"source_key": "k2", "translation": ""}});
    std::fs::write(folder.path().join(OVERRIDES_FILE), json!({"version": 1, "items": items}).to_string()).unwrap();
    let (accepted, rejected) = load_overrides(folder.path(), |key| (key == source_key(source)).then(|| source.to_owned()));
    assert_eq!(accepted, Overrides::from([(source_key(source), "Giá trị {v1} là 3".to_owned())]));
    assert_eq!(rejected, [json!({"id": "p1-02", "reason": "mục sai dạng"}), json!({"id": "p1-03", "reason": "bản dịch rỗng"})]);
    assert_eq!(ids_by_key(folder.path())[&source_key(source)], "p1-01");

    let nowhere = folder.path().join("none");
    assert!(load_overrides(&nowhere, |_| None).0.is_empty() && ids_by_key(&nowhere).is_empty() && load_user_glossary(&nowhere).is_empty());
    std::fs::write(folder.path().join(OVERRIDES_FILE), "{hỏng").unwrap();
    assert!(load_overrides(folder.path(), |_| None).0.is_empty());
}

#[test]
fn the_users_terms_replace_those_of_the_document() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join(USER_GLOSSARY_FILE), "source,target,tgt_lng\nRouter,bộ định tuyến,vi\nnew term,mới,vi\n,x,vi\n").unwrap();
    let (base, out) = (folder.path().join("base.csv"), folder.path().join("effective.csv"));
    std::fs::write(&base, "source,target,tgt_lng\r\nrouter,bộ chuyển,vi\r\nlayer,lớp,vi\r\n").unwrap();
    let user = load_user_glossary(folder.path());
    merge_glossary(&base, &user, &out).unwrap();
    let rows = [("Router", "bộ định tuyến"), ("layer", "lớp"), ("new term", "mới")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    assert_eq!(read_rows(&out).unwrap(), rows);

    assert_eq!(changed_terms(&user, &load_applied(folder.path())), ["Router", "new term"]);
    save_applied(folder.path(), &user).unwrap();
    let applied = load_applied(folder.path());
    assert!(changed_terms(&user, &applied).is_empty());
    let mut fewer = user.clone();
    fewer.shift_remove("new term");
    fewer["router"].1 = "khác".into();
    assert_eq!(changed_terms(&fewer, &applied), ["Router", "new term"], "another translation, and one that is gone");
    let saved = std::fs::read_to_string(folder.path().join(APPLIED_FILE)).unwrap();
    assert!(saved.starts_with("{\n \"router\": {\n  \"source\": \"Router\",\n  \"target\": \"bộ định tuyến\"\n },"), "{saved}");
}

/// The app refuses an edit by the same rule before it is saved, and runs the same cases.
#[test]
fn an_edit_is_refused_when_the_app_refuses_it() {
    let data: Value = serde_json::from_str(&std::fs::read_to_string(contracts("fixtures/override-guard-cases.json")).unwrap()).unwrap();
    for case in data["cases"].as_array().unwrap() {
        let (source, text) = (case["source"].as_str(), case["text"].as_str().unwrap());
        assert_eq!(strip(text), case["strip"].as_str().unwrap(), "{case}");
        assert_eq!(override_problem(source, text), case["raw"].as_str(), "{case}");
        assert_eq!(override_problem(source, strip(text)), case["stripped"].as_str(), "{case}");
    }
}

/// The rule is the one of the app's list of changes, on the same cases.
#[test]
fn what_waits_for_a_rebuild_is_what_the_app_says() {
    let data: Value = serde_json::from_str(&std::fs::read_to_string(contracts("fixtures/pending-changes-cases.json")).unwrap()).unwrap();
    for case in data["cases"].as_array().unwrap() {
        let (name, folder) = (&case["name"], tempfile::tempdir().unwrap());
        let mut records = data["records"].as_array().unwrap().clone();
        let memory = Memory::new(None, "en");
        for record in records.iter_mut().rev() {
            let key = record["source_key"].as_str().unwrap();
            let is_unknown = case["without_memory"].as_array().is_some_and(|keys| keys.contains(&key.into()));
            if let Some(out) = data["memory"][key].as_str().filter(|_| !is_unknown) {
                memory.put(key, record["src_raw"].as_str().unwrap(), out);
            }
            if let Some(drawn) = case["records_override"].get(record["id"].as_str().unwrap()) {
                record["dst_raw"] = drawn.clone();
            }
        }
        std::fs::write(folder.path().join(OVERRIDES_FILE), json!({"version": 1, "items": case["overrides"]}).to_string()).unwrap();
        let terms = |name: &str| -> Terms {
            let rows = case[name].as_array().into_iter().flatten().map(|row| (row[0].as_str().unwrap().to_owned(), row[1].as_str().unwrap().to_owned()));
            rows.map(|row| (norm(&row.0), row)).collect()
        };
        write_rows(&folder.path().join(USER_GLOSSARY_FILE), terms("user_terms").values()).unwrap();
        save_applied(folder.path(), &terms("applied_terms")).unwrap();

        let expected = &case["expected"];
        let keys = ["edited_keys", "restored_keys", "term_keys"].into_iter().flat_map(|kind| expected[kind].as_array().unwrap());
        let keys: HashSet<String> = keys.map(|key| key.as_str().unwrap().to_owned()).collect();
        assert_eq!(pending_keys(folder.path(), &records, &memory), keys, "{name}");
        let pages: BTreeSet<usize> = expected["pages"].as_array().unwrap().iter().map(|page| page.as_u64().unwrap() as usize - 1).collect();
        assert_eq!(affected_pages(folder.path(), &records, &memory), pages, "{name}");
    }
}
