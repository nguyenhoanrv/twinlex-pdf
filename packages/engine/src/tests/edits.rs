use serde_json::json;

use crate::edits::*;
use crate::glossary::table::read_rows;
use crate::memory::source_key;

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
