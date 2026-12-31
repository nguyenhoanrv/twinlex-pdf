//! Changing the translation: what the core accepts, what waits for a rebuild, and the dialogs. The rules are the core's, whose cases these
//! tests read.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use desktop_core::contracts::overrides::OverrideItem;
use desktop_core::sidecar_files::UserTerm;
use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;
use serde_json::{Value, json};

use super::Ui;
use super::core::Core;
use super::pdf::Page;
use super::reader::{main_key, source_page};
use crate::edits::glossary::{Row, changed, in_text, merge, set};
use crate::edits::guard::{Problem, explain, norm_term, problem, readable, strip, token_label};
use crate::edits::pending::{Fate, fate, keys_with, not_of_the_machine};
use crate::edits::term_match::{Occurrence, occurrence, searchable};
use crate::queue::jobs::Kind;
use crate::reader::Side;
use crate::reader::editing::Standing;
use crate::reader::paragraph_map::ParagraphMap;
use crate::reader::preview::{paper_and_ink, plain};

fn cases(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/contracts/fixtures").join(file);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn terms(rows: &[(&str, &str)]) -> Vec<UserTerm> {
    rows.iter().map(|(source, target)| UserTerm { source: (*source).into(), target: (*target).into() }).collect()
}

// ---------- The rules of the core ----------

#[test]
fn an_edit_is_refused_when_the_core_refuses_it() {
    let file = cases("override-guard-cases.json");
    assert!(list(&file["cases"]).len() > 50);
    for case in list(&file["cases"]) {
        let text = case["text"].as_str().unwrap();
        assert_eq!(strip(text), case["strip"].as_str().unwrap(), "{case}");
        let Some(source) = case["source"].as_str() else { continue };
        assert_eq!(problem(source, strip(text)).map(Problem::code), case["stripped"].as_str(), "{case}");
    }
}

#[test]
fn a_term_is_found_where_the_core_finds_it() {
    let file = cases("term-match-cases.json");
    for case in list(&file["cases"]) {
        let found = occurrence(case["term"].as_str().unwrap(), &searchable(case["text"].as_str().unwrap()));
        let found = found.map(|occurrence| if occurrence == Occurrence::Word { "word" } else { "inside" });
        assert_eq!(found, case["expected"].as_str(), "{case}");
    }
}

#[test]
fn what_waits_for_a_rebuild_is_what_the_core_would_rebuild() {
    let file = cases("pending-changes-cases.json");
    let memory: BTreeMap<String, String> = serde_json::from_value(file["memory"].clone()).unwrap();
    for case in list(&file["cases"]) {
        let records: Vec<Value> = list(&file["records"])
            .iter()
            .map(|record| {
                let mut record = record.clone();
                if let Some(text) = case["records_override"].get(record["id"].as_str().unwrap()) {
                    record["dst_raw"] = text.clone();
                }
                for (key, value) in [("kind", json!("body")), ("src_box", json!([0, 0, 1, 1])), ("dst_boxes", json!([])), ("dst_text", json!("")), ("src_text", json!(""))] {
                    record[key] = value;
                }
                record
            })
            .collect();
        let map = ParagraphMap::parse(&json!({"version": 1, "paragraphs": records})).unwrap();
        let edits: Vec<OverrideItem> = case["overrides"]
            .as_object()
            .unwrap()
            .values()
            .map(|edit| OverrideItem {
                source_key: edit["source_key"].as_str().unwrap().into(),
                src_text: String::new(),
                translation: edit["translation"].as_str().unwrap().into(),
            })
            .collect();
        let of = |key: &str| -> Vec<UserTerm> {
            list(&case[key]).iter().map(|term| UserTerm { source: term[0].as_str().unwrap().into(), target: term[1].as_str().unwrap().into() }).collect()
        };
        let keys: HashSet<&str> = edits.iter().map(|edit| edit.source_key.as_str()).collect();
        let edited: BTreeSet<String> = edits.iter().filter(|edit| fate(&map, edit) == Fate::Waits).map(|edit| edit.source_key.clone()).collect();
        let restored: BTreeSet<String> =
            not_of_the_machine(&map, &memory).into_iter().map(|(key, _)| key).filter(|key| !keys.contains(key.as_str())).collect();
        let changed = changed(&of("user_terms"), &of("applied_terms"));
        let with_term: BTreeSet<String> = keys_with(&map, &changed.iter().map(String::as_str).collect::<Vec<_>>()).into_iter().map(str::to_owned).collect();
        let expected = |key: &str| -> BTreeSet<String> { serde_json::from_value(case["expected"][key].clone()).unwrap() };
        assert_eq!(edited, expected("edited_keys"), "{case}");
        assert_eq!(restored, expected("restored_keys"), "{case}");
        assert_eq!(changed.into_iter().collect::<BTreeSet<_>>(), expected("terms"), "{case}");
        assert_eq!(with_term, expected("term_keys"), "{case}");
    }
}

#[test]
fn a_refusal_names_what_is_missing_and_what_is_too_much() {
    let source = "{v1}Value is 3.5 of 10 <b>here</b>";
    assert_eq!(explain(source, "{v1}Giá trị 3,5 trên 10 <b>đây</b>"), None);
    let why = explain(source, "Giá trị 3,5 trên 10 <b>đây</b> <i>").unwrap();
    assert!(why.contains("đang thiếu {v1}; có thêm <i>"), "{why}");
    let why = explain(source, "{v1}Giá trị 3,5 trên 11 <b>đây</b>").unwrap();
    assert!(why.starts_with("Thiếu số 10 có trong bản gốc; có thêm số 11 không có trong bản gốc."), "{why}");
    assert!(explain(source, " \n").unwrap().contains("đang trống"));
}

#[test]
fn the_core_s_words_are_made_readable() {
    assert_eq!(["{v12}", "<b>", "</b>", "<style id='2'>", "</style>"].map(token_label), ["ƒ12", "B", "/B", "kiểu 2", "/kiểu"]);
    assert_eq!(token_label("[[một dấu rất là dài của lõi]]"), "[[một dấu rất là …");
    assert_eq!(readable("Với {v1}  thì <style id='2'>đúng</style>"), "Với ƒ1 thì đúng");
    assert_eq!(norm_term("  Neural \n Network "), "neural network");
}

// ---------- Terms ----------

#[test]
fn the_user_s_terms_take_the_place_of_the_core_s() {
    let base = terms(&[("Attention", "chú ý"), ("layer", "lớp"), ("", "x")]);
    let rows = merge(&base, &terms(&[("attention", "sự chú ý"), ("token", "từ tố")]));
    let row = |source: &str, target: &str, base: Option<&str>, edited| Row { source: source.into(), target: target.into(), base: base.map(Into::into), edited };
    let expected = [row("attention", "sự chú ý", Some("chú ý"), true), row("layer", "lớp", Some("lớp"), false), row("token", "từ tố", None, true)];
    assert_eq!(rows, expected);

    // Back to what the core found: no line of the user's is needed.
    let user = set(&[], &base, "attention", "sự chú ý").unwrap();
    assert_eq!(user, terms(&[("Attention", "sự chú ý")]));
    assert_eq!(set(&user, &base, "ATTENTION", " chú ý "), Some(Vec::new()));
    assert_eq!(set(&user, &base, "attention", "  "), None);

    // Only the words of a text, not what stands inside others.
    let found = in_text("The factor of attention layers", &terms(&[("actor", "diễn viên"), ("layer", "lớp")]), &user);
    assert_eq!(found.iter().map(|row| row.target.as_str()).collect::<Vec<_>>(), ["lớp", "sự chú ý"]);
}

// ---------- The text over the page ----------

#[test]
fn a_new_text_takes_the_formulas_from_the_page() {
    let (raw, shown) = ("BERT{v1}(Ens.{v2}TriviaQA) <style id='3'>86.2 92.2</style>", "BERTLARGE (Ens. + TriviaQA) 86.2 92.2");
    assert_eq!(plain("Mô hình BERT{v1} cộng{v2}\n<style id='3'>86.2 92.2</style>", raw, shown), "Mô hình BERTLARGE cộng+ 86.2 92.2");
    assert_eq!(plain("Với {v1} bất kỳ", "Cho {v1} là số", "chữ khác hẳn"), "Với (công thức) bất kỳ");
    assert_eq!(plain("{v1} và {v2}", "{v1}{v2} là số", "xy là số"), "(công thức) và (công thức)");
    assert_eq!(plain("= {v1}", "{v1}", "x + y"), "= x + y");
}

#[test]
fn a_new_text_has_the_colours_of_the_old_one() {
    let look = |runs: &[(usize, [u8; 3])]| {
        let pixels = runs.iter().flat_map(|(n, pixel)| std::iter::repeat_n(*pixel, *n));
        let (paper, ink) = paper_and_ink(pixels);
        [paper, ink].map(|c| [c.b, c.g, c.r].map(|v| (v * 255.0).round() as u8))
    };
    assert_eq!(look(&[(90, [90, 40, 20]), (10, [255; 3])]), [[90, 40, 20], [255; 3]]);
    // No text there: whatever can be read.
    assert_eq!(look(&[(50, [255; 3])])[1], [0; 3]);
    assert_eq!(look(&[(50, [10; 3])])[1], [255; 3]);
}

// ---------- In the app ----------

const TEXTS: [(&str, &str, &str, &str); 3] = [
    ("p1-0", "one", "The attention layer has {v1} heads and 8 rows", "Tầng chú ý có {v1} đầu và 8 hàng"),
    ("p1-1", "two", "A short line", "Một dòng ngắn"),
    ("p2-0", "two", "A short line", "Một dòng ngắn"),
];

fn map() -> String {
    let records: Vec<Value> = TEXTS
        .iter()
        .map(|(id, key, source, translation)| {
            let top = if id.ends_with('0') { 0.14 } else { 0.5 };
            json!({
                "id": id, "page": id[1..2].parse::<u32>().unwrap(), "kind": "body", "source_key": key, "src_box": [0.15, top, 0.85, top + 0.08],
                "dst_boxes": [[0.15, top, 0.85, top + 0.08]], "src_text": source.replace("{v1}", "h"), "dst_text": translation.replace("{v1}", "h"),
                "src_raw": source, "dst_raw": translation,
            })
        })
        .collect();
    json!({"version": 1, "generator": "test", "source_pdf": "a.pdf", "run_started_at": "", "paragraphs": records}).to_string()
}

pub struct Book(pub PathBuf);

impl Book {
    pub fn dir(&self) -> PathBuf {
        self.0.with_file_name("paper-vi")
    }

    pub fn put(&self, name: &str, text: &str) {
        std::fs::write(self.dir().join(name), text).unwrap();
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir().join(name)).unwrap()).unwrap()
    }

    /// Paragraphs with an edit, and the edits.
    fn edits(&self) -> Vec<(String, String)> {
        let file = self.json("overrides.json");
        file["items"].as_object().unwrap().iter().map(|(id, edit)| (id.clone(), edit["translation"].as_str().unwrap().to_owned())).collect()
    }

    pub fn change_result(&self, change: impl FnOnce(&mut Value)) {
        let mut result = self.json("result.json");
        change(&mut result);
        self.put("result.json", &result.to_string());
    }
}

impl<'a> Ui<'a> {
    /// A translated document of two pages with a glossary and a translation memory. `prepare` may change its files before it opens.
    pub fn editing(cx: &'a mut TestAppContext, prepare: impl FnOnce(&Book)) -> (Self, Core, Book) {
        let mut ui = Ui::new(cx);
        let core = ui.with_core();
        let page = Page { size: (600, 800), ..source_page() };
        let book = Book(ui.files.book("paper", &[source_page(), source_page()], &[page.clone(), page], &map(), None));
        let memory: serde_json::Map<String, Value> = TEXTS.iter().map(|(_, key, source, out)| ((*key).into(), json!({"src": source, "out": out}))).collect();
        book.put("translations.json", &json!({"version": 1, "items": memory}).to_string());
        book.put("paper.glossary.csv", "source,target,tgt_lng\r\nattention,chú ý,vi\r\nlayer,tầng,vi\r\n");
        book.change_result(|result| result["glossary"] = json!(book.dir().join("paper.glossary.csv")));
        prepare(&book);
        ui.open(&book.0);
        ui.settle();
        ui.wait_until("the edits are read", |ui| ui.read(|reader, cx| reader.edits().is_some_and(|edits| !edits.read(cx).is_loading())));
        (ui, core, book)
    }

    fn edit(&mut self, paragraph: &str) {
        self.update(|reader, window, cx| reader.edit_paragraph(paragraph, window, cx));
        self.frame();
        assert!(self.shows("edit-dialog"));
    }

    pub fn standing(&mut self) -> Option<Standing> {
        self.read(|reader, cx| reader.standing(cx))
    }

    pub fn field(&mut self) -> String {
        self.window(|window, cx| window.focused_input(cx).map(|input| input.value(cx).to_string())).unwrap_or_default()
    }

    /// Paragraphs whose new text is drawn over the page.
    fn previewed(&mut self) -> Vec<(String, String)> {
        let edits = self.read(|reader, cx| reader.pane(Side::Translation).read(cx).edits().to_vec());
        let mut shown: Vec<_> = edits.into_iter().filter_map(|edit| Some((edit.id, edit.text?.text.to_string()))).collect();
        shown.sort();
        shown
    }
}

fn own(id: &str, text: &str) -> (String, String) {
    (id.into(), text.into())
}

#[gpui_kit::test]
fn an_edit_shows_on_every_page_with_the_same_text_and_waits_for_a_rebuild(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    assert_eq!(ui.standing(), None);
    ui.edit("p1-1");
    ui.press("end");
    ui.type_text(" mới");
    ui.click("edit-save");
    assert!(!ui.has_dialog());
    assert_eq!(book.edits(), [own("p1-1", "Một dòng ngắn mới")]);
    assert_eq!(ui.previewed(), [own("p1-1", "Một dòng ngắn mới"), own("p2-0", "Một dòng ngắn mới")]);
    assert_eq!(ui.standing(), Some(Standing::Rebuild(1)));
    // The other paragraph has the same edit, and changing it there makes no second one.
    ui.edit("p2-0");
    assert_eq!(ui.field(), "Một dòng ngắn mới");
    ui.press("end");
    ui.type_text(" nữa");
    ui.click("edit-save");
    assert_eq!(book.edits(), [own("p1-1", "Một dòng ngắn mới nữa")]);
    // Back to the machine's translation, and back again.
    ui.edit("p1-1");
    ui.click("edit-restore");
    assert!(book.edits().is_empty() && ui.previewed().is_empty());
    ui.press_label("Hoàn tác");
    assert_eq!(book.edits(), [own("p1-1", "Một dòng ngắn mới nữa")]);
}

#[gpui_kit::test]
fn a_formula_cannot_be_lost(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    ui.edit("p1-0");
    // One step over the chip deletes all of it.
    ui.press(&main_key("a"));
    ui.type_text("Có đầu và 8 hàng");
    assert!(ui.shows("edit-problem") && ui.shows(("missing-token", 0usize)));
    ui.click("edit-save");
    assert!(ui.has_dialog() && !book.dir().join("overrides.json").exists());
    ui.click(("missing-token", 0usize));
    assert_eq!(ui.field(), "Có đầu và 8 hàng{v1}");
    assert!(!ui.shows("edit-problem"));
    ui.press("backspace");
    assert_eq!(ui.field(), "Có đầu và 8 hàng");
    // A tag that is typed becomes a chip too.
    ui.type_text("{v1}");
    ui.press("backspace");
    assert_eq!(ui.field(), "Có đầu và 8 hàng");
    ui.click(("missing-token", 0usize));
    ui.type_text(" 9");
    assert!(ui.shows("edit-problem"));
    ui.press("backspace");
    ui.click("edit-save");
    assert_eq!(book.edits(), [own("p1-0", "Có đầu và 8 hàng{v1} ")]);
}

#[gpui_kit::test]
fn nothing_is_edited_while_the_core_works_on_the_document(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::editing(cx, |_| {});
    ui.edit("p1-1");
    ui.press("end");
    ui.type_text(" mới");
    // Cmd+Enter saves and rebuilds.
    ui.press(&main_key("enter"));
    assert!(!ui.has_dialog());
    ui.until_translating();
    assert!(core.runs()[0].contains("--rebuild"));
    assert!(matches!(ui.standing(), Some(Standing::Working(job)) if job.kind == Kind::Rebuild));
    ui.click("standing-button");
    assert!(ui.shows("standing-details") && ui.shows("standing-stop"));
    ui.press("escape");
    assert!(ui.read(|reader, cx| reader.edits_locked(cx)).is_some());
    ui.update(|reader, window, cx| reader.edit_paragraph("p1-0", window, cx));
    ui.frame();
    assert!(!ui.has_dialog());
    // The new PDF has the edit, and nothing waits.
    let made = map().replace("Một dòng ngắn", "Một dòng ngắn mới");
    core.makes(&book.0);
    std::fs::write(ui.home.path().join("core/made/paragraphs.json"), made).unwrap();
    std::fs::write(book.dir().join("overrides.json"), std::fs::read(ui.home.path().join("core/made/overrides.json")).unwrap()).unwrap();
    core.go();
    ui.until_idle();
    ui.wait_until("the new translation is there", |ui| ui.standing().is_none());
    assert!(ui.previewed().is_empty());
}

#[gpui_kit::test]
fn what_is_unticked_is_taken_back(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::editing(cx, |book| {
        book.put("overrides.json", &json!({"version": 1, "items": {"p1-1": {"source_key": "two", "src_text": "", "translation": "Dòng sửa"}}}).to_string());
        book.put("glossary-user.csv", "source,target,tgt_lng\r\nattention,tập trung,vi\r\n");
    });
    assert_eq!(ui.standing(), Some(Standing::Rebuild(2)));
    ui.click("standing-button");
    assert!(ui.shows("rebuild-dialog") && ui.shows(("change", 0usize)) && ui.shows(("change", 1usize)));
    // The edit costs nothing; the changed term asks the model about one paragraph.
    let summary = ui.read(|reader, cx| {
        let changes = reader.edits().unwrap().read(cx).changes();
        reader.rebuild_summary(&changes.iter().collect::<Vec<_>>(), cx)
    });
    assert_eq!((summary.paragraphs, summary.applied, summary.asked), (3, 2, 1));
    assert!(summary.line().contains("1 đoạn chứa thuật ngữ đã đổi gọi lại AI"), "{}", summary.line());
    ui.click(("change", 0usize));
    ui.click(("change", 1usize));
    ui.click("rebuild-go");
    assert!(!ui.has_dialog() && core.runs().is_empty());
    assert!(book.edits().is_empty());
    assert_eq!(ui.standing(), None);
    ui.click("toast-action");
    assert_eq!(book.edits(), [own("p1-1", "Dòng sửa")]);
    assert_eq!(ui.standing(), Some(Standing::Rebuild(2)));
    ui.click("standing-button");
    ui.click("rebuild-go");
    ui.until_translating();
    assert!(core.runs()[0].contains("--rebuild"));
    core.go();
}

#[gpui_kit::test]
fn taking_back_keeps_what_the_pdf_shows(cx: &mut TestAppContext) {
    // The PDF has an earlier edit, and the user went on to another one.
    let (mut ui, _, book) = Ui::editing(cx, |book| {
        book.put("paragraphs.json", &map().replace("Một dòng ngắn", "Dòng sửa cũ"));
        book.put("overrides.json", &json!({"version": 1, "items": {"p1-1": {"source_key": "two", "src_text": "", "translation": "Dòng sửa mới"}}}).to_string());
    });
    let cancel = |ui: &mut Ui| {
        ui.update(|reader, window, cx| {
            let changes = reader.edits().unwrap().read(cx).changes();
            assert_eq!(changes.len(), 1);
            reader.cancel_edits(&changes, false, window, cx);
        });
        ui.frame();
    };
    cancel(&mut ui);
    assert_eq!(book.edits(), [own("p1-1", "Dòng sửa cũ")]);
    assert_eq!(ui.standing(), None);
    // Without the edit the PDF still shows it: that waits too, and is taken back by keeping the edit.
    ui.edit("p1-1");
    ui.click("edit-restore");
    assert_eq!((ui.standing(), ui.previewed().len()), (Some(Standing::Rebuild(1)), 2));
    cancel(&mut ui);
    assert_eq!(book.edits(), [own("p1-1", "Dòng sửa cũ")]);
}

#[gpui_kit::test]
fn a_refused_edit_says_why_and_can_be_dropped(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |book| {
        book.put("overrides.json", &json!({"version": 1, "items": {"p1-0": {"source_key": "one", "src_text": "", "translation": "mất số"}}}).to_string());
        book.change_result(|result| result["override_rejected"] = json!([{"id": "p1-0", "reason": "số khác chữ nguồn"}]));
    });
    assert_eq!(ui.standing(), Some(Standing::Refused(1, "p1-0".into())));
    assert!(ui.previewed().is_empty());
    // The label on the page and the button lead to the same card.
    ui.click(gpui_kit::SharedString::from("refused-p1-0"));
    assert!(ui.shows("card-refused"));
    ui.press("escape");
    ui.click("standing-button");
    assert!(ui.shows("card-refused"));
    ui.click("refused-fix");
    assert!(ui.shows("edit-dialog"));
    assert_eq!(ui.field(), "mất số");
    ui.press("escape");
    ui.click("standing-button");
    ui.click("refused-drop");
    assert!(book.edits().is_empty() && ui.standing().is_none() && !ui.shows("card-refused"));
}

#[gpui_kit::test]
fn a_broken_file_of_edits_is_left_alone(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |book| book.put("overrides.json", "{ hỏng"));
    assert!(ui.read(|reader, cx| reader.edits_locked(cx)).is_some_and(|why| why.contains("overrides.json")));
    ui.update(|reader, window, cx| reader.edit_paragraph("p1-1", window, cx));
    ui.frame();
    assert!(!ui.has_dialog());
    assert_eq!(std::fs::read_to_string(book.dir().join("overrides.json")).unwrap(), "{ hỏng");
}

#[gpui_kit::test]
fn a_copy_without_the_last_edits_is_mentioned(cx: &mut TestAppContext) {
    let (mut ui, _, _) = Ui::editing(cx, |book| book.put("glossary-user.csv", "source,target,tgt_lng\r\nattention,tập trung,vi\r\n"));
    ui.press(&main_key("s"));
    assert!(ui.has_dialog() && ui.shows("copy-as-is"));
    ui.click("copy-rebuild");
    assert!(ui.shows("rebuild-dialog"));
}

#[gpui_kit::test]
fn a_translation_without_a_paragraph_map_says_what_does_not_work(cx: &mut TestAppContext) {
    let (mut ui, _, _) = Ui::editing(cx, |book| {
        std::fs::remove_file(book.dir().join("paragraphs.json")).unwrap();
        book.change_result(|result| result["paragraph_map_error"] = json!("hết bộ nhớ"));
    });
    assert!(matches!(ui.standing(), Some(Standing::Unlinked(why)) if why.contains("hết bộ nhớ")));
    ui.click("standing-button");
    assert!(ui.shows("standing-details"));
}
